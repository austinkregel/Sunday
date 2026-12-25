//! Sessions: terminals on the person's machines, games streamed from them, and Rebase, each full
//! screen on a virtual console of its own (docs/decisions.md D8, D28, D38).
//!
//! A session is a program apart from Home, so either can end without the other. systemd
//! holds a socket for each console, `SUNDAY_RUN/sunday-sessions/<slot>`. Connecting to it
//! starts the session (package/sunday-ui/sunday-session@.service), and over it the two
//! talk for as long as both are there: Home sends `Order`s, and the session `Report`s.
//! Each is a line of JSON.

pub mod connect;
pub mod control;
mod program;

use std::io::Write;
use std::ops::RangeInclusive;
use std::path::PathBuf;

use sunday_kit::server::Sunshine;

use serde::{Deserialize, Serialize};
pub use sunday_kit::{console, link};
use sunday_kit::terminal::{self, Place, Wish};

/// The consoles for sessions. Home is on the first, and the maintenance login on the
/// twelfth.
pub const SLOTS: RangeInclusive<u8> = 2..=11;

/// The directory with the sockets and the signs of what is running: /run on the device.
const RUN_VAR: &str = "SUNDAY_RUN";

/// The key that shows each console.
const KEYS: [&str; 12] = ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"];

pub fn key(slot: u8) -> &'static str {
    KEYS[usize::from(slot) - 1]
}

pub fn socket(slot: u8) -> PathBuf {
    run().join("sunday-sessions").join(slot.to_string())
}

/// Connecting to the socket of a console with no session would start one. While one runs,
/// this directory is there (RuntimeDirectory= in its unit).
pub fn is_running(slot: u8) -> bool {
    run().join(format!("sunday-session-{slot}")).exists()
}

/// Where the guard has a diagnostics report put for Home to send: Home's own directory.
pub fn collected_report() -> PathBuf {
    run().join("sunday-ui/report.txt")
}

fn run() -> PathBuf {
    crate::required(RUN_VAR).into()
}

/// What Home tells a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    /// The first thing a new session hears.
    Open(Open),
    /// Home was started again, and wants to know what is there.
    Hello,
    /// End what runs on the machine, and then the session.
    End,
    /// End the session only. What runs on the machine goes on.
    Close,
}

/// What a session is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Open {
    Terminal(Login),
    Game(Stream),
    Rebase,
}

/// The sessions there can be on a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Terminal,
    Game,
}

impl Open {
    /// The machine that it is on. Rebase is on none.
    pub fn machine(&self) -> Option<&str> {
        match self {
            Open::Terminal(login) => Some(&login.machine),
            Open::Game(stream) => Some(&stream.machine),
            Open::Rebase => None,
        }
    }

    pub fn kind(&self) -> Option<Kind> {
        match self {
            Open::Terminal(_) => Some(Kind::Terminal),
            Open::Game(_) => Some(Kind::Game),
            Open::Rebase => None,
        }
    }

    /// The machine and the kind, for one on a machine.
    pub fn place(&self) -> Option<(String, Kind)> {
        self.machine().map(str::to_owned).zip(self.kind())
    }

    /// What it is called.
    pub fn name(&self) -> &str {
        match self {
            Open::Terminal(login) => &login.name,
            Open::Game(stream) => &stream.name,
            Open::Rebase => "Rebase",
        }
    }
}

/// An app streamed from a machine, with Moonlight (src/moonlight.rs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stream {
    /// The machine, as the server knows it, and as people do.
    pub machine: String,
    pub name: String,
    pub sunshine: Sunshine,
    /// As Sunshine names it.
    pub app: String,
    /// The person's Moonlight keys, paired with it.
    pub keys: PathBuf,
}

/// A terminal to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// The machine, as the server knows it, and as people do.
    pub machine: String,
    pub name: String,
    /// The account to sign in to on it.
    pub user: String,
    /// The terminal to go back to, if it is known.
    pub resume: Option<String>,
}

impl Login {
    pub fn place(&self) -> Place {
        Place { machine: self.machine.clone(), name: self.name.clone(), user: self.user.clone() }
    }
}

impl From<Order> for Wish {
    fn from(order: Order) -> Wish {
        match order {
            Order::End => Wish::End,
            // Whatever else Home says now, it is done with the session.
            Order::Open(_) | Order::Hello | Order::Close => Wish::LetGo,
        }
    }
}

/// What a session tells Home, at each change and to each Home that connects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub open: Open,
    /// When it was started, in Unix milliseconds.
    pub started: Option<i64>,
    pub state: State,
    /// The files with changes that are lost if it is ended now. Only Rebase has any.
    pub unsaved: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Connecting,
    Connected,
    /// The connection was lost, at this time in Unix milliseconds. The terminal goes on.
    Reconnecting { since: i64, why: String },
    /// The same, until the person signs in again on Home.
    SignedOut { since: i64 },
    /// It ended by itself. A terminal's `resume` says whether it can be gone back to.
    Ended { why: String },
    /// Nothing was opened. The session ends with this.
    Failed { why: String },
    /// The person is done with it. The session ends with this.
    Finished,
}

impl From<terminal::State> for State {
    fn from(state: terminal::State) -> State {
        match state {
            terminal::State::Connecting => State::Connecting,
            terminal::State::Connected => State::Connected,
            terminal::State::Reconnecting { since, why } => State::Reconnecting { since, why },
            terminal::State::SignedOut { since } => State::SignedOut { since },
            terminal::State::Ended { why } => State::Ended { why },
            terminal::State::Finished => State::Finished,
        }
    }
}

/// Writes one message.
pub fn say(mut to: impl Write, message: &impl Serialize) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    to.write_all(&line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_lines() {
        let open = Open::Terminal(Login { machine: "a1".into(), name: "two\nlines".into(), user: "ada".into(), resume: None });
        let mut line = Vec::new();
        say(&mut line, &Order::Open(open.clone())).unwrap();
        assert_eq!(line.iter().filter(|b| **b == b'\n').count(), 1);
        assert_eq!(serde_json::from_slice::<Order>(&line).unwrap(), Order::Open(open));
        assert_eq!(serde_json::from_str::<Order>(r#""hello""#).unwrap(), Order::Hello);
    }

    #[test]
    fn a_terminals_states_are_what_home_reads() {
        let told = |state: terminal::State| serde_json::to_string(&State::from(state)).unwrap();
        assert_eq!(told(terminal::State::Connecting), r#""connecting""#);
        assert_eq!(told(terminal::State::Connected), r#""connected""#);
        assert_eq!(told(terminal::State::Reconnecting { since: 5, why: "down".into() }), r#"{"reconnecting":{"since":5,"why":"down"}}"#);
        assert_eq!(told(terminal::State::SignedOut { since: 6 }), r#"{"signed_out":{"since":6}}"#);
        assert_eq!(told(terminal::State::Ended { why: "bye".into() }), r#"{"ended":{"why":"bye"}}"#);
        assert_eq!(told(terminal::State::Finished), r#""finished""#);
    }

    #[test]
    fn orders_are_wishes() {
        assert!(matches!(Wish::from(Order::End), Wish::End));
        assert!(matches!(Wish::from(Order::Close), Wish::LetGo));
        assert!(matches!(Wish::from(Order::Hello), Wish::LetGo));
    }
}
