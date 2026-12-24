//! Home's work with Moonlight (moonlight.rs), kept off the screen's thread: pairing, which waits
//! for a person to type the PIN into Sunshine, and asking what a machine offers to stream.
//!
//! Each piece of work has a number from Home, and what is said about it carries the number, so
//! that Home can tell an answer to what it asks now from one to something it gave up.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use iced::futures::Stream;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use sunday_kit::environment;
use sunday_kit::server::Sunshine;

use crate::moonlight::{self, Moonlight};
use crate::threads::AbortOnPanic;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// What a machine offers to stream, for one person. Pairs first unless their keys are
    /// paired with it already, or `pair` asks for it anyway.
    Look { job: u64, machine: String, sunshine: Sunshine, email: String, pin: String, pair: bool },
    /// Home doesn't want it any more. Pairing stops.
    Cancel(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Ready(Handle),
    /// The device has to pair: the PIN is to be typed into Sunshine.
    Pairing(u64),
    Apps { job: u64, keys: PathBuf, result: Result<Vec<String>, Failed> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub why: String,
    /// Sunday took the keys for paired with it. Sunshine may have forgotten them.
    pub was_paired: bool,
}

#[derive(Debug, Clone)]
pub struct Handle(mpsc::Sender<Command>);

impl PartialEq for Handle {
    fn eq(&self, _: &Handle) -> bool {
        true
    }
}

impl Eq for Handle {}

impl Handle {
    pub fn send(&self, command: Command) {
        self.0.send(command).expect("the thread runs as long as the program");
    }
}

#[cfg(test)]
pub fn test_handle() -> (Handle, mpsc::Receiver<Command>) {
    let (commands, receiver) = mpsc::channel();
    (Handle(commands), receiver)
}

/// Starts the thread and returns its events. The keys are kept in the state directory.
pub fn start() -> impl Stream<Item = Event> {
    let (events, stream) = unbounded();
    let (sender, commands) = mpsc::channel();
    let state_directory = environment::state_directory();
    let games = Games { state_directory, program: moonlight::PROGRAM.into(), events, jobs: Arc::default(), one_pairing: Arc::default() };
    spawn("games", move || games.run(Handle(sender), &commands));
    stream
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    let work = move || {
        let _guard = AbortOnPanic;
        work();
    };
    thread::Builder::new().name(name.into()).spawn(work).expect("cannot start a thread for games");
}

/// Work that Home may cancel: whether it has, and the pairing, while one runs.
#[derive(Default)]
struct Job {
    cancelled: AtomicBool,
    pairing: Mutex<Option<OwnedFd>>,
}

impl Job {
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(process) = &*self.pairing.lock().expect("no thread panics with it") {
            // This fails only when it has ended already.
            let _ = pidfd_send_signal(process, Signal::KILL);
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

#[derive(Clone)]
struct Games {
    state_directory: PathBuf,
    program: PathBuf,
    events: UnboundedSender<Event>,
    jobs: Arc<Mutex<HashMap<u64, Arc<Job>>>>,
    /// Held from before a pairing until Sunshine knows of it no more: what withdraws one must
    /// not reach the next.
    one_pairing: Arc<Mutex<()>>,
}

impl Games {
    fn run(&self, handle: Handle, commands: &mpsc::Receiver<Command>) {
        self.tell(Event::Ready(handle));
        for command in commands {
            match command {
                Command::Look { job, machine, sunshine, email, pin, pair } => {
                    let work = Arc::new(Job::default());
                    self.jobs.lock().expect("no thread panics with it").insert(job, work.clone());
                    let mut moonlight = Moonlight::new(moonlight::keys(&self.state_directory, &email), sunshine);
                    moonlight.program = self.program.clone();
                    let games = self.clone();
                    spawn("game", move || {
                        let result = games.look(job, &work, &machine, &moonlight, &pin, pair);
                        games.jobs.lock().expect("no thread panics with it").remove(&job);
                        if let Some(result) = result.filter(|_| !work.is_cancelled()) {
                            games.tell(Event::Apps { job, keys: moonlight.keys.clone(), result });
                        }
                    });
                }
                Command::Cancel(job) => {
                    if let Some(work) = self.jobs.lock().expect("no thread panics with it").get(&job) {
                        work.cancel();
                    }
                }
            }
        }
    }

    /// `None` when it was cancelled.
    fn look(&self, job: u64, work: &Job, machine: &str, moonlight: &Moonlight, pin: &str, pair: bool) -> Option<Result<Vec<String>, Failed>> {
        let failed = |why, was_paired| Some(Err(Failed { why, was_paired }));
        let paired = match moonlight::paired(&moonlight.keys) {
            Ok(paired) => paired.contains(machine),
            Err(why) => return failed(why, false),
        };
        if paired && !pair {
            return Some(moonlight.apps().map_err(|why| Failed { why, was_paired: true }));
        }
        if let Err(why) = moonlight::set_paired(&moonlight.keys, machine, false) {
            return failed(why, false);
        }
        let _one = self.one_pairing.lock().expect("no thread panics with it");
        if work.is_cancelled() {
            return None;
        }
        // One may be left from before the device was started again.
        if let Err(why) = moonlight.withdraw() {
            return failed(why, false);
        }
        self.tell(Event::Pairing(job));
        let child = match moonlight.pair(pin) {
            Ok(child) => child,
            Err(e) => return failed(format!("Sunday can't start {}: {e}", moonlight.program.display()), false),
        };
        {
            let mut pairing = work.pairing.lock().expect("no thread panics with it");
            *pairing = Some(pidfd_open(Pid::from_child(&child), PidfdFlags::empty()).expect("a child is there until it is waited for"));
        }
        // It may have been cancelled before there was anything to stop.
        if work.is_cancelled() {
            work.cancel();
        }
        let ended = moonlight::ended(child, None);
        if work.is_cancelled() {
            // The next pairing does it again, so this one may fail.
            if let Err(why) = moonlight.withdraw() {
                log::warn!("withdrawing the pairing with {machine}: {why}");
            }
            return None;
        }
        log::info!("pairing with {machine}: {ended:?}");
        if let Err(why) = ended.and_then(|ended| ended.failure()) {
            return failed(why, false);
        }
        // It ends with status 0 when pairing fails, and doesn't always say why.
        let apps = moonlight.apps().map_err(|why| Failed { why: format!("Pairing didn't work: {why}"), was_paired: false });
        if apps.is_ok()
            && let Err(why) = moonlight::set_paired(&moonlight.keys, machine, true)
        {
            return failed(why, false);
        }
        Some(apps)
    }

    /// The screen only goes away when the program ends.
    fn tell(&self, event: Event) {
        let _ = self.events.unbounded_send(event);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use iced::futures::channel::mpsc::{TryRecvError, UnboundedReceiver};
    use sunday_kit::testing::temporary_directory;

    use super::*;
    use crate::moonlight::tests::{stand_in, sunshine};

    /// A thread with a stand-in for moonlight. Pairing writes a file that `list` then needs.
    fn games(name: &str, pair: &str) -> (Handle, UnboundedReceiver<Event>, PathBuf) {
        let script = format!(
            r#"case $1 in
pair) {pair} ;;
list) [ -e "$(dirname "$0")/paired" ] || {{ echo 'You must pair with the PC first' >&2; exit 255; }}; echo '1. Desktop' ;;
esac"#
        );
        let stand_in = stand_in(name, &script);
        let (events, stream) = unbounded();
        let (sender, commands) = mpsc::channel();
        let state_directory = temporary_directory(&format!("{name}-state"));
        let games = Games { state_directory: state_directory.clone(), program: stand_in.program, events, jobs: Arc::default(), one_pairing: Arc::default() };
        thread::spawn(move || games.run(Handle(sender), &commands));
        let mut stream = stream;
        let Some(Event::Ready(handle)) = next(&mut stream) else { panic!("it says it is ready") };
        (handle, stream, state_directory)
    }

    fn next(events: &mut UnboundedReceiver<Event>) -> Option<Event> {
        let until = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match events.try_recv() {
                Ok(event) => return Some(event),
                Err(TryRecvError::Closed) => return None,
                Err(TryRecvError::Empty) if std::time::Instant::now() < until => thread::sleep(Duration::from_millis(10)),
                Err(TryRecvError::Empty) => panic!("no event in time"),
            }
        }
    }

    fn look(job: u64, pair: bool, sunshine: &Sunshine) -> Command {
        Command::Look { job, machine: "studio".into(), sunshine: sunshine.clone(), email: "ada@example.com".into(), pin: "0042".into(), pair }
    }

    fn apps(event: Option<Event>) -> Result<Vec<String>, Failed> {
        let Some(Event::Apps { result, .. }) = event else { panic!("{event:?}") };
        result
    }

    #[test]
    fn pairs_once_then_lists() {
        let (sunshine, _requests) = sunshine();
        let (handle, mut events, state) = games("games-pair", r#"echo "PIN $3"; touch "$(dirname "$0")/paired""#);
        handle.send(look(1, false, &sunshine));
        assert_eq!(next(&mut events), Some(Event::Pairing(1)));
        assert_eq!(apps(next(&mut events)), Ok(vec!["Desktop".to_owned()]));
        let keys = moonlight::keys(&state, "ada@example.com");
        assert!(moonlight::paired(&keys).unwrap().contains("studio"));

        // Paired now, so it only lists.
        handle.send(look(2, false, &sunshine));
        assert_eq!(apps(next(&mut events)), Ok(vec!["Desktop".to_owned()]));
    }

    #[test]
    fn a_pairing_that_fails_says_why() {
        let (sunshine, _requests) = sunshine();
        let (handle, mut events, _) = games("games-wrong", "echo 'Failed to pair to server: wrong PIN' >&2");
        handle.send(look(1, false, &sunshine));
        assert_eq!(next(&mut events), Some(Event::Pairing(1)));
        assert_eq!(apps(next(&mut events)), Err(Failed { why: "Failed to pair to server: wrong PIN".into(), was_paired: false }));

        // Nothing said, and still not paired.
        let (handle, mut events, _) = games("games-silent", "true");
        handle.send(look(1, false, &sunshine));
        next(&mut events);
        let failed = apps(next(&mut events)).unwrap_err();
        assert_eq!(failed.why, "Pairing didn't work: You must pair with the PC first");
    }

    #[test]
    fn sunshine_that_forgot_is_said() {
        let (sunshine, _requests) = sunshine();
        let (handle, mut events, state) = games("games-forgot", "true");
        moonlight::set_paired(&moonlight::keys(&state, "ada@example.com"), "studio", true).unwrap();
        handle.send(look(1, false, &sunshine));
        assert_eq!(apps(next(&mut events)), Err(Failed { why: "You must pair with the PC first".into(), was_paired: true }));
    }

    #[test]
    fn pairing_can_be_cancelled() {
        let (sunshine, requests) = sunshine();
        let (handle, mut events, _) = games("games-cancel", "exec sleep 60");
        handle.send(look(1, false, &sunshine));
        assert_eq!(next(&mut events), Some(Event::Pairing(1)));
        assert_eq!(requests.try_iter().count(), 1, "one that may be left is withdrawn");
        handle.send(Command::Cancel(1));
        // The next one is heard, and nothing about the first.
        handle.send(look(2, true, &sunshine));
        assert_eq!(next(&mut events), Some(Event::Pairing(2)));
        assert_eq!(requests.try_iter().count(), 2, "the first was withdrawn before the second began");
        handle.send(Command::Cancel(2));
        handle.send(Command::Cancel(7));
    }

    #[test]
    fn sunshine_that_isnt_there_is_said() {
        let (handle, mut events, _) = games("games-gone", "true");
        let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        handle.send(look(1, false, &Sunshine { address: "127.0.0.1".into(), port }));
        let failed = apps(next(&mut events)).unwrap_err();
        assert!(failed.why.starts_with("Sunshine doesn't answer"), "{failed:?}");
    }
}
