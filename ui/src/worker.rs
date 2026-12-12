//! The thread that signs in and keeps the machine list current, so the screen never
//! waits for the network or for a key. It reports with `Event`s and takes `Command`s.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use iced::futures::Stream;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};

use crate::account::Account;
use crate::key::{KeyError, SecurityKey, UsbKeys};
use crate::server::{ListError, Machine, Server};
use crate::signin::{self, SignInError, Step};

/// How long a fetched machine list stands before the next one.
const REFRESH: Duration = Duration::from_secs(5);
/// The longest wait between tries that fail, in seconds.
const LONGEST_WAIT: u64 = 30;

/// Where the worker runs: the server it talks to and where the account is kept.
#[derive(Debug, Clone)]
pub struct Setup {
    pub server: Server,
    pub state_directory: PathBuf,
}

impl std::hash::Hash for Setup {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.server.origin().hash(state);
        self.state_directory.hash(state);
    }
}

#[derive(Debug, Clone)]
pub enum Command {
    /// Sign in as this email from now on.
    Email(String),
    /// Ask for the email again.
    ChangeEmail,
    /// Try again now, instead of when the wait is over.
    Retry,
    /// Remember the account used on this machine.
    Login { machine: String, account: String },
}

#[derive(Debug, Clone)]
pub enum Event {
    Ready(Handle),
    /// The accounts used before, by machine.
    Logins(BTreeMap<String, String>),
    /// Sunday needs the person's email; `problem` says why the last one was refused.
    AskEmail { current: String, problem: Option<String> },
    /// Signing in as this email.
    SigningIn { email: String },
    Step(Step),
    /// The key that was touched isn't registered; still waiting for one that is.
    UnknownKey,
    /// Sign-in can't go on by itself.
    Stopped(String),
    /// There is a session; the machine list follows.
    SignedIn,
    Machines(Vec<Machine>),
    /// A request to the server is starting.
    Trying,
    /// This host didn't answer.
    Failed { host: String, reason: String },
    /// A command has arrived. What follows takes it into account.
    Heard,
}

#[derive(Debug, Clone)]
pub struct Handle {
    commands: mpsc::Sender<Command>,
    interrupt: Arc<AtomicBool>,
}

impl Handle {
    /// Sends first and interrupts second: the worker clears the interruption before
    /// it looks for commands, so in this order it can't miss one.
    pub fn send(&self, command: Command) {
        self.commands.send(command).expect("the worker runs as long as the program");
        self.interrupt.store(true, Ordering::SeqCst);
    }
}

/// A handle with nothing behind it but the other end of its queue.
#[cfg(test)]
pub fn test_handle() -> (Handle, mpsc::Receiver<Command>) {
    let (commands, receiver) = mpsc::channel();
    (Handle { commands, interrupt: Arc::default() }, receiver)
}

/// Starts the worker and returns its events.
pub fn start(setup: &Setup) -> impl Stream<Item = Event> + use<> {
    let (events, stream) = unbounded();
    let setup = setup.clone();
    thread::Builder::new()
        .name("worker".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            Worker::new(setup, UsbKeys, events).run()
        })
        .expect("cannot start the worker thread");
    stream
}

/// Without its threads the screen would stay as it is for ever, so a panic in one ends
/// the program, as a panic on the main thread does.
pub struct AbortOnPanic;

impl Drop for AbortOnPanic {
    fn drop(&mut self) {
        if thread::panicking() {
            std::process::abort();
        }
    }
}

/// The waits between failed tries: 2, 4, 8 seconds and so on, up to the longest.
pub struct Backoff {
    next: u64,
    longest: u64,
}

impl Backoff {
    const FIRST: u64 = 2;

    pub fn up_to(longest: u64) -> Backoff {
        Backoff { next: Self::FIRST, longest }
    }

    pub fn next(&mut self) -> Duration {
        let wait = self.next;
        self.next = (wait * 2).min(self.longest);
        Duration::from_secs(wait)
    }

    pub fn reset(&mut self) {
        self.next = Self::FIRST;
    }
}

struct Worker<K> {
    server: Server,
    account: Account,
    key: K,
    events: UnboundedSender<Event>,
    commands: mpsc::Receiver<Command>,
    interrupt: Arc<AtomicBool>,
    backoff: Backoff,
    /// Set while the email is being asked for, with the reason if there is one.
    asking: Option<Option<String>>,
}

impl<K: SecurityKey> Worker<K> {
    fn new(setup: Setup, key: K, events: UnboundedSender<Event>) -> Worker<K> {
        let (sender, commands) = mpsc::channel();
        let interrupt = Arc::new(AtomicBool::new(false));
        let account = Account::load(&setup.state_directory, &setup.server.origin()).unwrap_or_else(|e| panic!("{e}"));
        let worker = Worker {
            server: setup.server,
            account,
            key,
            events,
            commands,
            interrupt: interrupt.clone(),
            backoff: Backoff::up_to(LONGEST_WAIT),
            asking: None,
        };
        worker.tell(Event::Ready(Handle { commands: sender, interrupt }));
        worker.tell(Event::Logins(worker.account.logins().clone()));
        worker
    }

    /// The screen only goes away when the program ends.
    fn tell(&self, event: Event) {
        let _ = self.events.unbounded_send(event);
    }

    fn run(mut self) -> ! {
        loop {
            self.turn();
        }
    }

    fn turn(&mut self) {
        self.interrupt.store(false, Ordering::SeqCst);
        while let Ok(command) = self.commands.try_recv() {
            self.apply(command);
        }
        if let Some(session) = self.account.session().map(str::to_owned) {
            self.list_machines(&session);
            return;
        }
        match (self.asking.clone(), self.account.email().map(str::to_owned)) {
            (None, Some(email)) => self.sign_in(&email),
            (asking, email) => {
                self.tell(Event::AskEmail { current: email.unwrap_or_default(), problem: asking.flatten() });
                self.wait(None);
            }
        }
    }

    fn apply(&mut self, command: Command) {
        self.tell(Event::Heard);
        self.backoff.reset();
        match command {
            Command::Email(email) => {
                self.account.set_email(email);
                self.asking = None;
            }
            Command::ChangeEmail => self.asking = Some(None),
            Command::Retry => {}
            Command::Login { machine, account } => self.account.set_login(machine, account),
        }
    }

    /// Waits for a command, or for the time to pass if there is one.
    fn wait(&mut self, time: Option<Duration>) {
        let command = match time {
            Some(time) => self.commands.recv_timeout(time),
            None => self.commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match command {
            Ok(command) => self.apply(command),
            Err(RecvTimeoutError::Timeout) => {}
            // Every handle is gone: the program is ending.
            Err(RecvTimeoutError::Disconnected) => thread::park(),
        }
    }

    fn failed(&mut self, host: String, reason: String) {
        log::warn!("{host} can't be reached: {reason}");
        self.tell(Event::Failed { host, reason });
        let time = self.backoff.next();
        self.wait(Some(time));
    }

    fn list_machines(&mut self, session: &str) {
        self.tell(Event::SignedIn);
        self.tell(Event::Trying);
        match self.server.machines(session) {
            Ok(machines) => {
                self.tell(Event::Machines(machines));
                self.backoff.reset();
                self.wait(Some(REFRESH));
            }
            Err(ListError::SignedOut) => {
                log::info!("the session has ended");
                self.account.set_session(None);
            }
            Err(ListError::Failed(reason)) => self.failed(self.server.host().to_owned(), reason),
        }
    }

    fn sign_in(&mut self, email: &str) {
        self.tell(Event::SigningIn { email: email.to_owned() });
        self.tell(Event::Trying);
        let events = self.events.clone();
        let result = signin::sign_in(&self.server, email, &mut self.key, &self.interrupt, &mut |step| {
            let _ = events.unbounded_send(Event::Step(step));
        });
        match result {
            Ok(session) => {
                log::info!("signed in to {}", self.server.host());
                self.backoff.reset();
                self.account.set_session(Some(session));
            }
            // The challenge has a time limit, so a long wait takes a new one now and then.
            Err(SignInError::Key(KeyError::TimedOut | KeyError::Interrupted)) => self.backoff.reset(),
            Err(SignInError::Key(KeyError::NotRegistered)) => {
                self.backoff.reset();
                self.tell(Event::UnknownKey);
            }
            Err(SignInError::Unreachable { host, reason }) => self.failed(host, reason),
            Err(SignInError::Email(reason)) => self.asking = Some(Some(reason)),
            Err(e) => {
                log::error!("sign-in stopped: {e:?}");
                self.tell(Event::Stopped(e.to_string()));
                self.wait(None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_slow_down() {
        let mut backoff = Backoff::up_to(LONGEST_WAIT);
        let waits: Vec<u64> = (0..6).map(|_| backoff.next().as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 16, 30, 30]);
        backoff.reset();
        assert_eq!(backoff.next().as_secs(), 2);
    }
}
