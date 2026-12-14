//! Terminals on the person's machines, for any of Sunday's programs: login terminals that
//! belong to the machine, and that a program shows and types into.
//!
//! What the machine prints goes into an emulator (`Shared`), which the `Screen` widget draws
//! in the program's `Look`, and takes the keys and the mouse for. `connect` opens a terminal,
//! and a `Follower` keeps to it from then on, coming back to it after every interruption.
//! `start` does both on a thread of its own, for a program with several terminals. Such a
//! program also `keep`s those it will go back to, so that no other takes them.

mod boxes;
mod emulator;
mod find;
mod glyphs;
mod kept;
mod keys;
mod look;
mod open;
pub mod remote;
mod screen;
#[cfg(test)]
mod trials;

use std::thread;

use iced::futures::channel::mpsc::{UnboundedReceiver, unbounded};

pub use emulator::{Happening, Scrolled, Shared, Size};
pub use find::Found;
pub use kept::{keep, kept};
pub use look::{Look, Typeface};
pub use open::{Opened, Which, connect};
pub use remote::{Reports, State, Wish};
pub use screen::Screen;

use crate::account::Access;
use crate::link::{Mailbox, Sender, mailbox};
use crate::threads::AbortOnPanic;
use remote::Follower;

/// A machine, and the account to sign in to on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The machine, as the server knows it.
    pub machine: String,
    /// What people call it.
    pub name: String,
    pub user: String,
}

/// A terminal that is opened and followed on a thread of its own.
pub struct Terminal {
    /// What it shows, for the `Screen`.
    pub screen: Shared,
    /// What is wished of it. `Wish::LetGo` or `Wish::End` ends the thread, and nothing else
    /// does but the terminal's own end.
    pub wishes: Sender<Wish>,
}

/// Opens a new terminal, or goes back to the one with this session id, and follows it on a
/// thread of its own. What happens is on the channel, which ends after `Happening::Over`. A
/// terminal that can't be opened ends with `State::Ended`.
///
/// It attaches to a new one, lets go of it and attaches again, as `connect` and `Follower` do
/// between two programs: a terminal is looked at before anyone is shown it. One that is gone
/// back to was looked at then, and is waited for if its machine is away.
pub fn start(access: Access, place: Place, session: Option<String>, look: Look) -> (Terminal, UnboundedReceiver<Happening>) {
    let (happenings, happened) = unbounded();
    let screen = Shared::new(happenings, look);
    let (wishes, mailbox) = mailbox();
    let terminal = Terminal { screen: screen.clone(), wishes: wishes.clone() };
    thread::Builder::new()
        .name("terminal".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            let session = match session {
                Some(session) => Ok(session),
                None => match connect(&access, &place, &Which::New, &mailbox) {
                    Ok(Some(Opened { terminal, size })) => {
                        // What was wished of its size while it opened is for its follower.
                        if let Some((cols, rows)) = size {
                            wishes.send(Wish::Size { cols, rows });
                        }
                        screen.tell(Happening::Opened(terminal.session.clone()));
                        Ok(terminal.session)
                    }
                    Ok(None) => Err(State::Finished),
                    Err(why) => Err(State::Ended { why }),
                },
            };
            match session {
                Ok(session) => drop(Follower::new(&access, &screen, &mailbox, screen.clone(), &place, session).run()),
                Err(state) => screen.state(&state),
            }
            screen.tell(Happening::Over);
        })
        .expect("cannot start the terminal's thread");
    (terminal, happened)
}

/// Follows an open terminal to its end, on this thread, and says how it ended. `screen` hears
/// each state as a `Happening`, besides `reports`.
pub fn follow(access: &Access, place: &Place, session: String, wishes: &Mailbox<Wish>, screen: &Shared, reports: &dyn Reports) -> State {
    Follower::new(access, &Told { screen, reports }, wishes, screen.clone(), place, session).run()
}

impl Reports for Shared {
    fn state(&self, state: &State) {
        self.tell(Happening::State(state.clone()));
    }

    fn gone(&self) {
        self.tell(Happening::Gone);
    }
}

/// Passes what a follower reports on to the screen's own thread, too.
struct Told<'a> {
    screen: &'a Shared,
    reports: &'a dyn Reports,
}

impl Reports for Told<'_> {
    fn state(&self, state: &State) {
        self.screen.state(state);
        self.reports.state(state);
    }

    fn gone(&self) {
        self.screen.gone();
        self.reports.gone();
    }
}
