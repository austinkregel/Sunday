//! The thread that signs in and keeps the machine list current, so the screen never
//! waits for the network or for a key. It reports with `Event`s and takes `Command`s.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use iced::futures::Stream;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};

use crate::account::{Access, Account};
use crate::key::{KeyError, SecurityKey, UsbKeys};
use crate::known;
use crate::report;
use crate::server::{ListError, Machine, Server};
use crate::session::collected_report;
use crate::signin::{self, SignInError, SignedIn, Step};
use crate::threads::{AbortOnPanic, Backoff};

/// How long a fetched machine list stands before the next one.
const REFRESH: Duration = Duration::from_secs(5);
/// How long one request to a key that unlocks the device stands before the next one.
const UNLOCK_ROUND: Duration = Duration::from_secs(60);
/// The longest wait between tries that fail, in seconds.
const LONGEST_WAIT: u64 = 30;
/// Why a report can't be sent.
const SIGNED_OUT: &str = "the sign-in has ended. Sign in, and send it again";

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
    /// The device is locked, or not any more. Until a key unlocks it, nothing else is done.
    Locked(bool),
    /// Unlock by signing in again (true), as with a key that is new here, or with a key that
    /// is known.
    Anew(bool),
    /// Forget the session and sign in again, as the same person.
    SignOut,
    /// Send the diagnostics report that the guard has had written.
    SendReport,
    /// Forget the session and end: another server comes, with a worker of its own.
    Stop,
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
    /// There is a session for this email; the machine list follows.
    SignedIn { email: String },
    /// Waiting for a key that unlocks the device.
    Unlocking { email: String },
    /// The person has shown that it is them.
    Unlocked,
    Machines(Vec<Machine>),
    /// A request to the server is starting.
    Trying,
    /// This host didn't answer.
    Failed { host: String, reason: String },
    /// What became of a report: the name the server keeps it under, or why it isn't there.
    /// It is about nothing else, so it counts whatever was asked since.
    ReportSent(Result<String, String>),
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
pub fn start(setup: &Access) -> impl Stream<Item = Event> + use<> {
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
    locked: bool,
    /// The person wants to sign in again to unlock it.
    anew: bool,
    /// The server has said that the session is over, while the device was locked.
    expired: Arc<AtomicBool>,
    /// It has been told to end.
    stopped: bool,
}

impl<K: SecurityKey> Worker<K> {
    fn new(setup: Access, key: K, events: UnboundedSender<Event>) -> Worker<K> {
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
            locked: false,
            anew: false,
            expired: Arc::default(),
            stopped: false,
        };
        worker.tell(Event::Ready(Handle { commands: sender, interrupt }));
        worker.tell(Event::Logins(worker.account.logins().clone()));
        worker
    }

    /// The screen only goes away when the program ends.
    fn tell(&self, event: Event) {
        let _ = self.events.unbounded_send(event);
    }

    fn run(mut self) {
        while !self.stopped {
            self.turn();
        }
        log::info!("the worker for {} has ended", self.server.host());
    }

    fn turn(&mut self) {
        self.interrupt.store(false, Ordering::SeqCst);
        while let Ok(command) = self.commands.try_recv() {
            self.apply(command);
        }
        if self.stopped {
            return;
        }
        // Then signing in is what unlocks it, with one touch for both.
        if self.expired.swap(false, Ordering::SeqCst) {
            self.account.set_session(None);
        }
        if let Some(session) = self.account.session().map(str::to_owned) {
            match (self.locked, self.account.email().map(str::to_owned)) {
                (false, _) => return self.list_machines(&session),
                (true, Some(email)) if self.asking.is_none() => {
                    return if self.anew || self.account.keys().is_empty() { self.sign_in(&email) } else { self.unlock(email, session) };
                }
                (true, _) => {}
            }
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
            Command::Locked(locked) => (self.locked, self.anew) = (locked, false),
            Command::Anew(anew) => self.anew = anew,
            Command::SignOut => {
                log::info!("signed out");
                self.account.set_session(None);
                self.asking = None;
            }
            Command::SendReport => self.send_report(),
            Command::Stop => {
                self.account.set_session(None);
                self.stopped = true;
            }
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
        let time = self.backoff.wait();
        self.wait(Some(time));
    }

    fn list_machines(&mut self, session: &str) {
        let email = self.account.email().expect("a session is for someone whose email is known").to_owned();
        self.tell(Event::SignedIn { email });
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

    /// Waits for a touch of a key that has signed in here before. This needs no network.
    fn unlock(&mut self, email: String, session: String) {
        self.tell(Event::Unlocking { email });
        self.ask_whether_expired(session);
        let events = self.events.clone();
        let result = known::unlock(self.account.keys(), &mut self.key, UNLOCK_ROUND, &self.interrupt, &mut |step| {
            let _ = events.unbounded_send(Event::Step(step));
        });
        match result {
            Ok(key) => {
                log::info!("unlocked");
                self.account.set_key(key);
                self.unlocked();
            }
            Err(KeyError::TimedOut | KeyError::Interrupted) => {}
            Err(KeyError::NotRegistered) => self.tell(Event::UnknownKey),
            Err(e) => self.stopped(&SignInError::Key(e)),
        }
    }

    /// Without waiting for the answer: there may be no network, and the key has to work anyway.
    fn ask_whether_expired(&self, session: String) {
        let (server, expired, interrupt) = (self.server.clone(), self.expired.clone(), self.interrupt.clone());
        let ask = move || {
            if server.machines(&session) == Err(ListError::SignedOut) {
                expired.store(true, Ordering::SeqCst);
                interrupt.store(true, Ordering::SeqCst);
            }
        };
        thread::Builder::new().name("expired".into()).spawn(ask).expect("cannot start a thread to ask the server");
    }

    /// Beside the rest: it can take a while, and a key has to unlock the device meanwhile.
    fn send_report(&self) {
        let Some(session) = self.account.session().map(str::to_owned) else {
            return self.tell(Event::ReportSent(Err(SIGNED_OUT.to_owned())));
        };
        let (server, events, expired, interrupt) = (self.server.clone(), self.events.clone(), self.expired.clone(), self.interrupt.clone());
        let send = move || {
            let sent = report::send(&server, &session, &collected_report()).map_err(|e| match e {
                ListError::SignedOut => {
                    expired.store(true, Ordering::SeqCst);
                    interrupt.store(true, Ordering::SeqCst);
                    SIGNED_OUT.to_owned()
                }
                ListError::Failed(why) => why,
            });
            match &sent {
                Ok(name) => log::info!("the report is on the server, as {name}"),
                Err(why) => log::error!("the report wasn't sent: {why}"),
            }
            let _ = events.unbounded_send(Event::ReportSent(sent));
        };
        thread::Builder::new().name("report".into()).spawn(send).expect("cannot start a thread to send the report");
    }

    fn unlocked(&mut self) {
        if std::mem::take(&mut self.locked) {
            self.anew = false;
            self.tell(Event::Unlocked);
        }
    }

    /// It can't go on by itself.
    fn stopped(&mut self, why: &SignInError) {
        log::error!("sign-in stopped: {why:?}");
        self.tell(Event::Stopped(why.to_string()));
        self.wait(None);
    }

    fn sign_in(&mut self, email: &str) {
        self.tell(Event::SigningIn { email: email.to_owned() });
        self.tell(Event::Trying);
        let events = self.events.clone();
        let result = signin::sign_in(&self.server, email, &mut self.key, &self.interrupt, &mut |step| {
            let _ = events.unbounded_send(Event::Step(step));
        });
        match result {
            Ok(SignedIn { session, key }) => {
                log::info!("signed in to {}", self.server.host());
                self.backoff.reset();
                self.account.set_session(Some(session));
                if let Some(key) = key {
                    self.account.set_key(key);
                }
                self.unlocked();
            }
            // The challenge has a time limit, so a long wait takes a new one now and then.
            Err(SignInError::Key(KeyError::TimedOut | KeyError::Interrupted)) => self.backoff.reset(),
            Err(SignInError::Key(KeyError::NotRegistered)) => {
                self.backoff.reset();
                self.tell(Event::UnknownKey);
            }
            Err(SignInError::Unreachable { host, reason }) => self.failed(host, reason),
            Err(SignInError::Email(reason)) => self.asking = Some(Some(reason)),
            Err(e) => self.stopped(&e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::known::tests::{SoftKey, signed_in_with};
    use crate::testing::temporary_directory;
    use iced::futures::channel::mpsc::UnboundedReceiver;

    /// Somebody who has signed in with the first of these keys, and has the second in hand. The
    /// server can't be reached.
    fn worker(name: &str, used: u8, in_hand: u8) -> (Worker<SoftKey>, UnboundedReceiver<Event>, Handle) {
        let setup = Access { server: Server::parse("http://localhost:1").unwrap(), state_directory: temporary_directory(name) };
        let mut account = Account::load(&setup.state_directory, &setup.server.origin()).unwrap();
        account.set_email("sam@example.com".into());
        account.set_session(Some("cookie".into()));
        account.set_key(signed_in_with(&SoftKey::new(used)));
        let (events, mut stream) = unbounded();
        let worker = Worker::new(setup, SoftKey::new(in_hand), events);
        let Ok(Event::Ready(handle)) = stream.try_recv() else { panic!("it starts with its handle") };
        (worker, stream, handle)
    }

    fn said(stream: &mut UnboundedReceiver<Event>) -> Vec<String> {
        std::iter::from_fn(|| stream.try_recv().ok()).map(|event| format!("{event:?}")).collect()
    }

    #[test]
    fn a_known_key_unlocks_without_the_network() {
        let (mut worker, mut stream, handle) = worker("unlocks", 1, 1);
        handle.send(Command::Locked(true));
        worker.turn();
        let said = said(&mut stream);
        assert_eq!(said[1..], ["Heard", r#"Unlocking { email: "sam@example.com" }"#, "Step(InsertKey)", "Step(TouchKey)", "Step(Checking)", "Unlocked"]);
        assert!(!worker.locked);
        assert_eq!(worker.account.keys()[0].public.len(), 1);
    }

    #[test]
    fn another_key_does_not() {
        let (mut worker, mut stream, handle) = worker("another", 1, 2);
        handle.send(Command::Locked(true));
        worker.turn();
        assert_eq!(said(&mut stream).last().unwrap(), "UnknownKey");
        assert!(worker.locked);
    }

    /// It signs in again for that, which takes the server.
    #[test]
    fn a_new_key_needs_the_server() {
        let (mut worker, mut stream, handle) = worker("anew", 1, 1);
        handle.send(Command::Locked(true));
        handle.send(Command::Anew(true));
        handle.send(Command::Retry);
        worker.backoff = Backoff::up_to(0);
        worker.turn();
        let said = said(&mut stream);
        assert!(said.contains(&r#"SigningIn { email: "sam@example.com" }"#.to_owned()), "{said:?}");
        assert!(said.last().unwrap().starts_with("Failed"), "{said:?}");
        assert!(worker.locked);
    }

    #[test]
    fn signing_out_keeps_the_person() {
        let (mut worker, mut stream, handle) = worker("worker-signout", 1, 1);
        handle.send(Command::SignOut);
        handle.send(Command::Retry);
        worker.backoff = Backoff::up_to(0);
        worker.turn();
        assert_eq!((worker.account.session(), worker.account.email(), worker.account.keys().len()), (None, Some("sam@example.com"), 1));
        assert!(said(&mut stream).iter().any(|event| event == r#"SigningIn { email: "sam@example.com" }"#));
    }

    #[test]
    fn a_report_needs_a_session() {
        let (mut worker, mut stream, handle) = worker("worker-report", 1, 1);
        worker.account.set_session(None);
        handle.send(Command::SendReport);
        worker.backoff = Backoff::up_to(0);
        worker.turn();
        assert!(said(&mut stream).iter().any(|event| event.starts_with("ReportSent(Err(\"the sign-in has ended")));
    }

    #[test]
    fn stopping_ends_it() {
        let (mut worker, mut stream, handle) = worker("worker-stop", 1, 1);
        handle.send(Command::Stop);
        worker.turn();
        assert_eq!((worker.stopped, worker.account.session()), (true, None));
        assert_eq!(said(&mut stream)[1..], ["Heard"], "it tried nothing more");
    }

    /// One touch is enough in the morning, when the session is over too.
    #[test]
    fn signing_in_unlocks_when_the_session_is_over() {
        let (mut worker, mut stream, handle) = worker("over", 1, 1);
        handle.send(Command::Locked(true));
        worker.expired.store(true, Ordering::SeqCst);
        worker.backoff = Backoff::up_to(0);
        worker.turn();
        assert!(said(&mut stream).iter().any(|event| event.starts_with("SigningIn")));
        assert_eq!(worker.account.session(), None);
    }
}
