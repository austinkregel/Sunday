//! The terminal on the machine, as seen from here. It belongs to the machine: this only
//! connects to it, and comes back to it after every interruption, however long.

use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::json;

use super::Place;
use crate::account::Access;
use crate::link::{ConnectError, Link, Mailbox, Next, Said};
use crate::server::Machine;
use crate::threads::Backoff;

/// How long an agent has to answer before it is asked again.
const ANSWER_WITHIN: Duration = Duration::from_secs(15);
/// How often to look whether the person has signed in again.
const SIGNED_IN_YET: Duration = Duration::from_secs(1);
/// The longest wait between tries, in seconds. Somebody may be looking at the screen.
const LONGEST_WAIT: u64 = 8;

/// What the server says about terminals. Other messages are for dashboards.
#[derive(Debug)]
pub enum About {
    Started { session: String, machine: String, user: Option<String> },
    Attached { session: String, user: String, offset: u64, end: u64 },
    Output { session: String, data: String, offset: u64 },
    Detached { session: String, reason: String },
    Closed { session: String, reason: String },
    /// Something couldn't be done; `session` is there if it was about one.
    Refused { session: Option<String>, message: String },
    List { request: String, terminals: Result<Vec<Listed>, String> },
    Machines(Vec<Machine>),
    /// The person isn't allowed to do this.
    Forbidden(String),
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Listed {
    pub session: String,
    pub user: String,
    pub started: i64,
}

impl About {
    pub fn read(said: &Said) -> Result<About, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Started {
            session: String,
            client_id: String,
            user: Option<String>,
        }
        #[derive(Deserialize)]
        struct Attached {
            session: String,
            user: String,
            offset: u64,
            end: u64,
        }
        #[derive(Deserialize)]
        struct Output {
            session: String,
            data: String,
            /// Only login terminals have it.
            #[serde(default)]
            offset: u64,
        }
        #[derive(Deserialize)]
        struct Over {
            session: String,
            #[serde(default)]
            reason: String,
        }
        #[derive(Deserialize)]
        struct Refused {
            session: Option<String>,
            message: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct List {
            request_id: String,
            terminals: Option<Vec<Listed>>,
            error: Option<String>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Machines {
            client_ids: Vec<Machine>,
        }
        #[derive(Deserialize)]
        struct Forbidden {
            error: String,
        }
        Ok(match said.event.as_str() {
            "shell_started" => {
                let m: Started = said.read()?;
                About::Started { session: m.session, machine: m.client_id, user: m.user }
            }
            "shell_attached" => {
                let m: Attached = said.read()?;
                About::Attached { session: m.session, user: m.user, offset: m.offset, end: m.end }
            }
            "shell_output" => {
                let m: Output = said.read()?;
                About::Output { session: m.session, data: m.data, offset: m.offset }
            }
            "shell_detached" => {
                let m: Over = said.read()?;
                About::Detached { session: m.session, reason: m.reason }
            }
            "shell_closed" => {
                let m: Over = said.read()?;
                About::Closed { session: m.session, reason: m.reason }
            }
            "shell_error" => {
                let m: Refused = said.read()?;
                About::Refused { session: m.session, message: m.message }
            }
            "shell_list_result" => {
                let m: List = said.read()?;
                let terminals = match m.error {
                    Some(why) => Err(why),
                    None => Ok(m.terminals.unwrap_or_default()),
                };
                About::List { request: m.request_id, terminals }
            }
            "client_list" => About::Machines(said.read::<Machines>()?.client_ids),
            "error" => About::Forbidden(said.read::<Forbidden>()?.error),
            _ => About::Other,
        })
    }
}

/// The screen the terminal is shown on.
pub trait Screen {
    /// Shows text. What is `old` was printed before this connection, so nothing in it is to
    /// be answered or acted on again. Returns what the terminal has to answer.
    fn show(&self, text: &str, old: bool) -> Vec<String>;
    /// Starts over with an empty screen.
    fn clear(&self);
    /// Ends waits that are part of showing text, and says when the next one is over.
    fn settle(&self) -> (Vec<String>, Option<Instant>);
}

/// What the person, through the screen or the program, wants done.
#[derive(Debug)]
pub enum Wish {
    Type(String),
    Size { cols: u16, rows: u16 },
    /// End what runs on the machine, and then follow it no more.
    End,
    /// Let go of it, so that what runs on the machine goes on.
    LetGo,
}

/// What a terminal is doing, for the person to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Connecting,
    Connected,
    /// The connection was lost, at this time in Unix milliseconds. The terminal goes on.
    Reconnecting { since: i64, why: String },
    /// The same, until the person signs in again.
    SignedOut { since: i64 },
    /// It ended by itself, or could not be opened. `Reports::gone` says whether it can be gone
    /// back to.
    Ended { why: String },
    /// The person is done with it.
    Finished,
}

/// Who hears from a `Follower` how the terminal is doing.
pub trait Reports {
    /// The state has changed.
    fn state(&self, state: &State);
    /// The terminal is gone for good: the machine closed it, and there is nothing to go back to.
    fn gone(&self);
}

/// Follows one terminal until it ends or is let go of.
pub struct Follower<'a, S> {
    access: &'a Access,
    reports: &'a dyn Reports,
    wishes: &'a Mailbox<Wish>,
    screen: S,
    /// The machine's id, and its name.
    machine: String,
    name: String,
    session: String,
    /// The last state that was reported.
    state: State,
    size: Option<(u16, u16)>,
    /// How much of what was printed the screen has.
    offset: u64,
    /// How much of it was printed before this connection.
    old: u64,
    attached: bool,
    /// The machine was asked for it, and hasn't answered.
    asked: bool,
    /// It is to be ended as soon as the machine answers.
    ending: bool,
    /// Something was typed, so there has been a person.
    used: bool,
}

/// Why one connection is over.
enum Over {
    /// Try again, and tell the person why meanwhile.
    Lost(String),
    /// The server wants the person to sign in.
    SignedOut(String),
    /// The session is over, with this state.
    Done(State),
}

impl<'a, S: Screen> Follower<'a, S> {
    pub fn new(access: &'a Access, reports: &'a dyn Reports, wishes: &'a Mailbox<Wish>, screen: S, place: &Place, session: String) -> Self {
        let (machine, name) = (place.machine.clone(), place.name.clone());
        let state = State::Connecting;
        Follower { access, reports, wishes, screen, machine, name, session, state, size: None, offset: 0, old: 0, attached: false, asked: false, ending: false, used: false }
    }

    /// Reports each state, the last one too, and returns it.
    pub fn run(mut self) -> State {
        let state = self.keep_on();
        self.report(state.clone());
        state
    }

    fn report(&mut self, state: State) {
        if state != self.state {
            self.reports.state(&state);
            self.state = state;
        }
    }

    fn keep_on(&mut self) -> State {
        let mut backoff = Backoff::up_to(LONGEST_WAIT);
        loop {
            let over = match self.access.cookie() {
                None => Over::SignedOut(String::new()),
                Some(cookie) => match Link::connect(&self.access.server, &cookie) {
                    Ok(mut link) => self.follow(&mut link, &mut backoff),
                    Err(ConnectError::SignedOut) => Over::SignedOut(cookie),
                    Err(ConnectError::Failed(why)) => Over::Lost(format!("{} can't be reached: {why}", self.access.server.host())),
                },
            };
            self.attached = false;
            self.asked = false;
            let done = match over {
                Over::Done(state) => return state,
                // Nobody is there to see it come back.
                _ if self.ending => return State::Finished,
                Over::Lost(why) => {
                    self.lost(why);
                    self.wait(Instant::now() + backoff.wait())
                }
                Over::SignedOut(cookie) => {
                    self.report(State::SignedOut { since: since(&self.state) });
                    loop {
                        let done = self.wait(Instant::now() + SIGNED_IN_YET);
                        if done.is_some() || self.access.cookie().is_some_and(|now| now != cookie) {
                            break done;
                        }
                    }
                }
            };
            if let Some(state) = done {
                return state;
            }
        }
    }

    fn lost(&mut self, why: String) {
        self.report(State::Reconnecting { since: since(&self.state), why });
    }

    /// Waits without a connection. What is typed meanwhile is dropped: the screen says so.
    fn wait(&mut self, until: Instant) -> Option<State> {
        while let Some(wish) = self.wishes.wait(until) {
            match wish {
                Wish::Type(_) => {}
                Wish::Size { cols, rows } => self.size = Some((cols, rows)),
                // Without a connection it can't be ended on the machine, so the wish is taken as being done with it.
                Wish::End | Wish::LetGo => return Some(State::Finished),
            }
        }
        None
    }

    fn follow(&mut self, link: &mut Link, backoff: &mut Backoff) -> Over {
        match self.follow_until(link, backoff) {
            Ok(over) => over,
            Err(why) => Over::Lost(format!("{}: {why}", self.access.server.host())),
        }
    }

    /// An error means that the connection is lost.
    fn follow_until(&mut self, link: &mut Link, backoff: &mut Backoff) -> Result<Over, String> {
        let mut ask_again = None;
        self.attach(link, &mut ask_again)?;
        loop {
            let (answers, settles) = self.screen.settle();
            self.answer(link, answers)?;
            let until = [ask_again, settles].into_iter().flatten().min();
            match link.next(self.wishes, until)? {
                Next::Time => {
                    if ask_again.is_some_and(|at| at <= Instant::now()) {
                        if self.ending {
                            return Ok(Over::Done(State::Finished));
                        }
                        self.lost("it doesn't answer".to_owned());
                        self.attach(link, &mut ask_again)?;
                    }
                }
                Next::Woken => {
                    while let Some(wish) = self.wishes.take() {
                        if let Some(over) = self.grant(link, wish)? {
                            return Ok(over);
                        }
                    }
                }
                Next::Said(said) => match About::read(&said)? {
                    About::Attached { session, offset, end, .. } if session == self.session => {
                        backoff.reset();
                        ask_again = None;
                        self.asked = false;
                        self.attached = true;
                        if self.ending {
                            self.end(link)?;
                            continue;
                        }
                        self.old = end;
                        let gap = offset != self.offset;
                        if gap {
                            self.screen.clear();
                            self.offset = offset;
                        }
                        self.report(State::Connected);
                        self.resize(link, gap && offset > 0)?;
                    }
                    About::Output { session, data, offset } if session == self.session && self.attached => {
                        let answers = self.show(&data, offset);
                        self.answer(link, answers)?;
                    }
                    About::Closed { session, reason } if session == self.session => {
                        self.reports.gone();
                        return Ok(Over::Done(self.closed(reason)));
                    }
                    About::Detached { session, reason } if session == self.session => {
                        self.attached = false;
                        self.asked = false;
                        // Taking it back by itself would make two screens fight over it.
                        if reason == "opened elsewhere" {
                            return Ok(Over::Done(State::Ended { why: "it was opened on another device".to_owned() }));
                        }
                        self.lost("the connection to it was lost".to_owned());
                        ask_again = Some(Instant::now() + ANSWER_WITHIN);
                    }
                    About::Refused { session: Some(session), .. } if session == self.session && self.ending => return Ok(Over::Done(State::Finished)),
                    About::Refused { session: Some(session), message } if session == self.session => {
                        self.attached = false;
                        self.asked = false;
                        self.lost(message);
                        ask_again = Some(Instant::now() + backoff.wait());
                    }
                    // Sent at every change, so this is the moment the machine is back.
                    About::Machines(machines) if !self.attached && !self.asked => {
                        if machines.iter().any(|m| m.id() == self.machine && m.connected) {
                            self.attach(link, &mut ask_again)?;
                        }
                    }
                    About::Forbidden(why) => return Ok(Over::Done(State::Ended { why })),
                    _ => {}
                },
            }
        }
    }

    fn attach(&mut self, link: &mut Link, ask_again: &mut Option<Instant>) -> Result<(), String> {
        self.asked = true;
        *ask_again = Some(Instant::now() + ANSWER_WITHIN);
        link.send("shell_attach", json!({ "clientId": self.machine, "session": self.session, "offset": self.offset }))
    }

    /// Passes the text on in two parts where the old ends and the new begins.
    fn show(&mut self, data: &str, offset: u64) -> Vec<String> {
        if offset <= self.offset {
            return Vec::new(); // the screen has it
        }
        let old = usize::try_from(self.old.saturating_sub(self.offset)).expect("smaller than memory");
        let (old, new) = data.split_at(data.ceil_char_boundary(old));
        self.offset = offset;
        if !old.is_empty() {
            self.screen.show(old, true);
        }
        if new.is_empty() { Vec::new() } else { self.screen.show(new, false) }
    }

    fn answer(&self, link: &mut Link, answers: Vec<String>) -> Result<(), String> {
        if self.attached && !answers.is_empty() {
            self.type_in(link, &answers.concat())?;
        }
        Ok(())
    }

    fn type_in(&self, link: &mut Link, text: &str) -> Result<(), String> {
        link.send("shell_input", json!({ "session": self.session, "data": text }))
    }

    /// `redraw`: the start of what the screen should have is forgotten, so a program that
    /// fills it has to draw it again, as it does when the size changes.
    fn resize(&self, link: &mut Link, redraw: bool) -> Result<(), String> {
        let Some((cols, rows)) = self.size else { return Ok(()) };
        let mut send = |rows: u16| link.send("shell_resize", json!({ "session": self.session, "cols": cols, "rows": rows }));
        if redraw {
            send(rows - 1)?;
        }
        send(rows)
    }

    fn grant(&mut self, link: &mut Link, wish: Wish) -> Result<Option<Over>, String> {
        match wish {
            Wish::Type(text) if self.attached => {
                self.used = true;
                self.type_in(link, &text)?;
            }
            Wish::Type(_) => {}
            Wish::Size { cols, rows } => {
                self.size = Some((cols, rows));
                if self.attached {
                    self.resize(link, false)?;
                }
            }
            Wish::End if self.attached => self.end(link)?,
            Wish::End if self.asked && !self.ending => self.ending = true,
            Wish::End | Wish::LetGo => {
                // Lets go of it at once, instead of when the server notices.
                link.send("shell_detach", json!({ "session": self.session }))?;
                return Ok(Some(Over::Done(State::Finished)));
            }
        }
        Ok(None)
    }

    /// The answer is shell_closed.
    fn end(&mut self, link: &mut Link) -> Result<(), String> {
        self.used = true;
        link.send("shell_close", json!({ "session": self.session }))
    }

    /// The end of the terminal. After a person ended it there is nothing to say; an end that
    /// came by itself is worth a word.
    fn closed(&self, reason: String) -> State {
        match reason.as_str() {
            "exit" | "operator closed" | "closed" if self.used => State::Finished,
            // What it printed last, still on the screen, says more: that the time for the
            // password was over, for example.
            why if why.starts_with("exit") => State::Ended { why: format!("{} closed it", self.name) },
            _ => State::Ended { why: reason },
        }
    }
}

/// When the connection was lost, given the state after it.
fn since(state: &State) -> i64 {
    match state {
        State::Reconnecting { since, .. } | State::SignedOut { since } => *since,
        _ => Timestamp::now().as_millisecond(),
    }
}
