//! Home's connections to its sessions (session/mod.rs), kept off the screen's thread. Each
//! is a thread that reads what the session reports. Home can end and come back while
//! sessions go on, so the first thing is to find those that are there.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use iced::futures::Stream;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};

use crate::session::{self, Open, Order, Report, SLOTS, State, console, say};
use crate::threads::AbortOnPanic;

/// A session that is ending has its console until it is gone. systemd ends one that hangs
/// after 5 seconds (package/sunday-ui/sunday-session@.service).
const ENDS_WITHIN: Duration = Duration::from_secs(10);
const LOOK_AGAIN: Duration = Duration::from_millis(50);
/// systemd closes the connections that wait when a session ends, so one made right after
/// that can be closed unheard. Then it is worth another try.
const TRIES: u32 = 3;
const BETWEEN_TRIES: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Start a session on this console, once the one before it is gone.
    Open { slot: u8, open: Open },
    Tell { slot: u8, order: Order },
    /// Show its console.
    Show(u8),
}

#[derive(Debug, Clone)]
pub enum Event {
    /// These consoles have a session. Their reports follow.
    Ready { handle: Handle, running: Vec<u8> },
    Report { slot: u8, report: Report },
    /// The session has ended. If it had a reason, it has reported that before.
    Gone(u8),
    /// Its console couldn't be shown.
    NotShown { slot: u8, why: String },
}

#[derive(Debug, Clone)]
pub struct Handle(mpsc::Sender<Command>);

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

/// Starts the thread and returns its events.
pub fn start() -> impl Stream<Item = Event> + use<> {
    let (events, stream) = unbounded();
    let (sender, commands) = mpsc::channel();
    let desk = Lines { events, lines: Arc::default() };
    spawn("sessions", move || desk.run(Handle(sender), &commands));
    stream
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    let work = move || {
        let _guard = AbortOnPanic;
        work();
    };
    thread::Builder::new().name(name.into()).spawn(work).expect("cannot start a thread for the sessions");
}

enum Line {
    /// Not there yet. An order meanwhile can only mean that it needn't come.
    Opening { wanted: bool },
    Open(UnixStream),
}

#[derive(Clone)]
struct Lines {
    events: UnboundedSender<Event>,
    lines: Arc<Mutex<HashMap<u8, Line>>>,
}

impl Lines {
    fn run(&self, handle: Handle, commands: &mpsc::Receiver<Command>) {
        let running: Vec<u8> = SLOTS.filter(|slot| session::is_running(*slot)).collect();
        self.tell(Event::Ready { handle, running: running.clone() });
        for slot in running {
            let lines = self.clone();
            spawn("session", move || {
                if let Err(e) = lines.hear(slot, &Order::Hello) {
                    log::warn!("the session on {} can't be asked: {e}", session::key(slot));
                }
                lines.gone(slot);
            });
        }
        for command in commands {
            match command {
                Command::Open { slot, open } => {
                    self.lock().insert(slot, Line::Opening { wanted: true });
                    let lines = self.clone();
                    spawn("session", move || {
                        if let Err(why) = lines.open(slot, &open) {
                            log::error!("no session on {}: {why}", session::key(slot));
                            lines.tell(Event::Report { slot, report: Report { open, started: None, state: State::Failed { why }, unsaved: Vec::new() } });
                        }
                        lines.gone(slot);
                    });
                }
                Command::Tell { slot, order } => match self.lock().get_mut(&slot) {
                    Some(Line::Opening { wanted }) => *wanted = false,
                    // If it doesn't arrive, the session is gone, and that is said anyway.
                    Some(Line::Open(line)) => drop(say(line, &order)),
                    None => {}
                },
                Command::Show(slot) => {
                    if let Err(e) = console::show(slot) {
                        log::error!("cannot show {}: {e}", session::key(slot));
                        self.tell(Event::NotShown { slot, why: e.to_string() });
                    }
                }
            }
        }
    }

    /// Starts a session and stays with it to its end.
    fn open(&self, slot: u8, open: &Open) -> Result<(), String> {
        for _ in 0..TRIES {
            let until = Instant::now() + ENDS_WITHIN;
            while session::is_running(slot) {
                if Instant::now() >= until {
                    return Err(format!("the session before it on {} doesn't end", session::key(slot)));
                }
                thread::sleep(LOOK_AGAIN);
            }
            if matches!(self.lock().get(&slot), Some(Line::Opening { wanted: false })) {
                return Ok(());
            }
            match self.hear(slot, &Order::Open(open.clone())) {
                Ok(0) => {}
                Ok(_) => return Ok(()),
                Err(e) => return Err(format!("Sunday can't start it: {e}")),
            }
            self.lock().insert(slot, Line::Opening { wanted: true });
            thread::sleep(BETWEEN_TRIES);
        }
        Err("it ended before it began".to_owned())
    }

    /// Connects, says this, and passes on what the session reports until it is gone. Returns
    /// how many reports there were.
    fn hear(&self, slot: u8, first: &Order) -> std::io::Result<usize> {
        let line = UnixStream::connect(session::socket(slot))?;
        // One that is closed already shows when reading.
        let _ = say(&line, first);
        let from = BufReader::new(line.try_clone()?);
        self.lock().insert(slot, Line::Open(line));
        let mut reports = 0;
        for said in from.lines() {
            let Ok(said) = said else { break };
            let report = serde_json::from_str(&said).map_err(|e| std::io::Error::other(format!("{said:?}: {e}")))?;
            reports += 1;
            self.tell(Event::Report { slot, report });
        }
        Ok(reports)
    }

    fn gone(&self, slot: u8) {
        self.lock().remove(&slot);
        self.tell(Event::Gone(slot));
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<u8, Line>> {
        self.lines.lock().expect("no thread panics with it")
    }

    /// The screen only goes away when the program ends.
    fn tell(&self, event: Event) {
        let _ = self.events.unbounded_send(event);
    }
}
