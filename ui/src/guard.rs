//! Home's connection to the guard (guard/), which keeps the device locked, puts it to sleep and
//! switches it off. Home shows nothing of the person's before it has heard from the guard
//! whether the device is locked.

use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use iced::futures::Stream;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use sunday_guard::{Ask, Say, say, socket};

use crate::threads::{AbortOnPanic, Backoff};

/// The longest wait before the next try to reach it, in seconds. systemd starts it again when
/// it ends.
const LONGEST_WAIT: u64 = 8;

#[derive(Debug, Clone)]
pub enum Event {
    /// The guard can be told things. What it knows follows.
    Here(Handle),
    Said(Say),
    /// It can't be reached.
    Gone(String),
}

#[derive(Debug, Clone)]
pub struct Handle(To);

#[derive(Debug, Clone)]
enum To {
    Guard(Arc<Mutex<UnixStream>>),
    #[cfg(test)]
    Test(std::sync::mpsc::Sender<Ask>),
}

impl Handle {
    pub fn send(&self, ask: Ask) {
        log::info!("{ask:?}");
        match &self.0 {
            // If it doesn't arrive, the guard is gone, and that is noticed anyway.
            To::Guard(line) => drop(say(&*line.lock().expect("no thread panics with it"), &ask)),
            #[cfg(test)]
            To::Test(to) => to.send(ask).expect("the test listens"),
        }
    }
}

#[cfg(test)]
pub fn test_handle() -> (Handle, std::sync::mpsc::Receiver<Ask>) {
    let (to, asked) = std::sync::mpsc::channel();
    (Handle(To::Test(to)), asked)
}

/// Starts the thread and returns its events.
pub fn start() -> impl Stream<Item = Event> + use<> {
    let (events, stream) = unbounded();
    let socket = socket(&PathBuf::from(crate::required("SUNDAY_RUN")));
    thread::Builder::new()
        .name("guard".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            let mut backoff = Backoff::up_to(LONGEST_WAIT);
            loop {
                let why = match follow(&socket, &events, &mut backoff) {
                    Ok(()) => "it ended".to_owned(),
                    Err(e) => e.to_string(),
                };
                log::error!("no guard at {}: {why}", socket.display());
                tell(&events, Event::Gone(why));
                thread::sleep(backoff.wait());
            }
        })
        .expect("cannot start the guard's thread");
    stream
}

/// Stays connected until the guard ends.
fn follow(socket: &PathBuf, events: &UnboundedSender<Event>, backoff: &mut Backoff) -> std::io::Result<()> {
    let line = UnixStream::connect(socket)?;
    let from = BufReader::new(line.try_clone()?);
    tell(events, Event::Here(Handle(To::Guard(Arc::new(Mutex::new(line))))));
    for said in from.lines() {
        let said = said?;
        backoff.reset();
        let said = serde_json::from_str(&said).map_err(|e| std::io::Error::other(format!("{said:?}: {e}")))?;
        tell(events, Event::Said(said));
    }
    Ok(())
}

/// The screen only goes away when the program ends.
fn tell(events: &UnboundedSender<Event>, event: Event) {
    let _ = events.unbounded_send(event);
}
