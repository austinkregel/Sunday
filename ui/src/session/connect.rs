//! `sunday-ui connect <slot>`: a session from its start. Rebase's is in rebase.rs. A
//! terminal's is this until there is something to show. Home
//! keeps the screen meanwhile, and says what went wrong if nothing comes of it.
//!
//! It opens the terminal, or finds the one that was left open, lets go of it again, switches
//! to the session's console, and then Cage takes its place, with `sunday-ui terminal` inside.
//! Cage can't be started before: it waits for its console to be the one showing.

use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde_json::json;

use super::control::{self, Control};
use super::link::{ConnectError, Link, Mailbox, Next, mailbox};
use super::remote::{About, Listed};
use super::{Login, Open, Order, Report, State, console, rebase, socket};
use crate::account::Access;
use crate::threads::AbortOnPanic;

/// What the next program is given: the descriptor of Home's connection, and the `Report`.
pub const HOME_VAR: &str = "SUNDAY_HOME_FD";
pub const REPORT_VAR: &str = "SUNDAY_SESSION";

/// How long the machine has to answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
/// How long the server has to name a terminal that nobody wants any more.
const NAMED_WITHIN: Duration = Duration::from_secs(2);
const LIST: &str = "open terminals";
/// How much of what a login prints is kept, in bytes, to say why it ended.
const PRINTED_MAX: usize = 2000;

/// Home is heard first, before anything here can fail: when a session that has begun ends,
/// Home notices.
pub fn run(slot: &str, access: impl FnOnce() -> Access) {
    let slot: u8 = slot.parse().ok().filter(|s| super::SLOTS.contains(s)).unwrap_or_else(|| panic!("{slot:?} is not a console for sessions"));
    let _guard = AbortOnPanic;
    let listener = control::socket();
    log::info!("session on {}, through {}", super::key(slot), socket(slot).display());
    let (home, open) = match control::first_order(&listener) {
        Ok(Some(first)) => first,
        Ok(None) => return log::info!("there is nothing to open"),
        Err(e) => panic!("cannot hear what to open: {e}"),
    };
    let login = match open {
        Open::Terminal(login) => login,
        Open::Rebase => return rebase::run(slot, listener, home),
    };
    log::info!("terminal on {} as {}", login.name, login.user);
    let access = access();

    let (orders, mailbox) = mailbox();
    let report = Report { open: Open::Terminal(login.clone()), started: None, state: State::Connecting };
    let control = Control::start(listener, Some(home), report, move |order| orders.send(order), |_| {});
    let opened = match connect(&access, &login, &mailbox) {
        Ok(Some(opened)) => opened,
        Ok(None) => return control.state(State::Finished),
        Err(why) => return control.state(State::Failed { why }),
    };
    control.report(|report| {
        report.open = Open::Terminal(Login { resume: Some(opened.session), ..login });
        report.started = Some(opened.started);
    });
    if let Err(e) = console::show(slot) {
        return control.state(State::Failed { why: format!("Sunday can't switch to {}: {e}", super::key(slot)) });
    }

    let mut cage = Command::new("cage");
    cage.args(["-s", "--"]).arg(std::env::current_exe().expect("this program has a path")).arg("terminal");
    cage.env(REPORT_VAR, serde_json::to_string(&control.now()).expect("a report is JSON"));
    if let Some(home) = control.hand_over() {
        cage.env(HOME_VAR, home.to_string());
    }
    // This only returns if it fails.
    let e = cage.exec();
    control.state(State::Failed { why: format!("Sunday can't start its screen: {e}") });
}

/// The terminal to show, or `None` when Home has changed its mind.
pub(super) fn connect(access: &Access, open: &Login, orders: &Mailbox<Order>) -> Result<Option<Listed>, String> {
    let host = access.server.host();
    let cookie = access.cookie().ok_or("you are signed out")?;
    let link = match Link::connect(&access.server, &cookie) {
        Ok(link) => link,
        Err(ConnectError::SignedOut) => return Err("you are signed out".to_owned()),
        Err(ConnectError::Failed(why)) => return Err(format!("{host} can't be reached: {why}")),
    };
    let mut opening = Opening { link, open, host, left: Vec::new(), step: Step::Listing, held: None, printed: String::new() };
    let opened = opening.run(orders);
    // Nobody will look at one that was started for nothing.
    if !matches!(opened, Ok(Some(_)))
        && let Some(Held { listed, ours: true }) = &opening.held
    {
        let _ = opening.link.send("shell_close", json!({ "session": listed.session }));
    }
    opening.link.close();
    opened
}

/// What was asked for and hasn't been answered yet.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Listing,
    Opening,
    LettingGo,
}

struct Held {
    listed: Listed,
    /// It was started here, and not found.
    ours: bool,
}

struct Opening<'a> {
    link: Link,
    open: &'a Login,
    host: &'a str,
    /// The terminals left open that haven't been tried.
    left: Vec<Listed>,
    step: Step,
    /// The terminal that is being opened.
    held: Option<Held>,
    /// The end of what a terminal started here has printed.
    printed: String,
}

impl Opening<'_> {
    fn run(&mut self, orders: &Mailbox<Order>) -> Result<Option<Listed>, String> {
        let Opening { open, host, .. } = *self;
        let until = Instant::now() + ANSWER_WITHIN;
        self.link.send("shell_list", json!({ "clientId": open.machine, "requestId": LIST }))?;
        loop {
            let said = match self.link.next(orders, Some(until))? {
                Next::Said(said) => said,
                Next::Time => {
                    return Err(match self.step {
                        Step::Listing => format!("{} doesn't answer", open.name),
                        Step::Opening => format!("{} didn't open it in time", open.name),
                        Step::LettingGo => format!("{host} doesn't answer"),
                    });
                }
                // Any order means that the person doesn't want it any more.
                Next::Woken if orders.take().is_some() => {
                    self.hear_its_name(orders)?;
                    return Ok(None);
                }
                Next::Woken => continue,
            };
            let holds = |session: &str| self.held.as_ref().is_some_and(|held| held.listed.session == session);
            match About::read(&said)? {
                About::List { request, terminals } if request == LIST && self.step == Step::Listing => {
                    self.left = terminals?;
                    self.take_one()?;
                }
                About::Started { session, machine, user } if machine == open.machine => {
                    self.hold_new(session);
                    if user.as_deref() != Some(&open.user) {
                        // It ignored the account, so this is a shell of the agent's own, as root.
                        return Err(format!("{host} can't open login terminals; it needs an update"));
                    }
                }
                About::Attached { session, user, .. } if holds(&session) => {
                    if user != open.user {
                        return Err(format!("{} opened a terminal for {user}", open.name));
                    }
                    // The next program attaches to it again. The machine has to be told before
                    // that, so the answer is waited for.
                    self.link.send("shell_detach", json!({ "session": session }))?;
                    self.step = Step::LettingGo;
                }
                About::Output { session, data, .. } if holds(&session) => {
                    self.printed.push_str(&data);
                    let too_much = self.printed.len().saturating_sub(PRINTED_MAX);
                    self.printed.drain(..self.printed.ceil_char_boundary(too_much));
                }
                About::Detached { session, reason } if holds(&session) => {
                    if self.step != Step::LettingGo {
                        return Err(reason);
                    }
                    let held = self.held.take().expect("it was just looked at");
                    return Ok(orders.take().is_none().then_some(held.listed));
                }
                About::Closed { session, reason } if holds(&session) => {
                    let held = self.held.take().expect("it was just looked at");
                    if held.ours {
                        let why = last_line(&self.printed).unwrap_or(reason);
                        return Err(format!("{} ended the login at once: {why}", open.name));
                    }
                    // The machine keeps one that has ended for a while, for someone to see how.
                    log::info!("the terminal opened at {} has ended: {reason}", at(held.listed.started));
                    self.take_one()?;
                }
                About::Refused { message, .. } => return Err(message),
                About::Forbidden(why) => return Err(why),
                _ => {}
            }
        }
    }

    /// A terminal that was asked for can only be closed once the server has named it.
    fn hear_its_name(&mut self, orders: &Mailbox<Order>) -> Result<(), String> {
        let until = Instant::now() + NAMED_WITHIN;
        while self.step == Step::Opening && self.held.is_none() {
            let said = match self.link.next(orders, Some(until))? {
                Next::Said(said) => said,
                Next::Woken => {
                    orders.take();
                    continue;
                }
                Next::Time => break,
            };
            match About::read(&said)? {
                About::Started { session, machine, .. } if machine == self.open.machine => self.hold_new(session),
                About::Refused { .. } | About::Forbidden(_) => break,
                _ => {}
            }
        }
        Ok(())
    }

    fn hold_new(&mut self, session: String) {
        let listed = Listed { session, user: self.open.user.clone(), started: Timestamp::now().as_millisecond() };
        self.held = Some(Held { listed, ours: true });
    }

    /// Asks for the next terminal that was left open, or for a new one.
    fn take_one(&mut self) -> Result<(), String> {
        self.step = Step::Opening;
        self.printed.clear();
        match left_open(&mut self.left, self.open) {
            Some(listed) => {
                log::info!("going back to the terminal opened at {}", at(listed.started));
                self.link.send("shell_attach", json!({ "clientId": self.open.machine, "session": listed.session, "offset": 0 }))?;
                self.held = Some(Held { listed, ours: false });
                Ok(())
            }
            None => self.link.send("shell_start", json!({ "clientId": self.open.machine, "user": self.open.user })),
        }
    }
}

/// The last line with words in it, without what is meant for a terminal.
fn last_line(printed: &str) -> Option<String> {
    let words = |line: &str| line.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_owned();
    printed.lines().rev().map(words).find(|line| !line.is_empty())
}

/// The terminal a person would want back: the one asked for, or else the last one they
/// opened there for the same account. It is taken out.
fn left_open(terminals: &mut Vec<Listed>, open: &Login) -> Option<Listed> {
    let asked_for = terminals.iter().position(|t| Some(&t.session) == open.resume.as_ref());
    let last = || (0..terminals.len()).filter(|at| terminals[*at].user == open.user).max_by_key(|at| terminals[*at].started);
    asked_for.or_else(last).map(|at| terminals.swap_remove(at))
}

fn at(milliseconds: i64) -> Timestamp {
    Timestamp::from_millisecond(milliseconds).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_one_left_open() {
        let listed = |session: &str, user: &str, started| Listed { session: session.into(), user: user.into(), started };
        let there = || vec![listed("a", "ada", 1), listed("b", "ada", 2), listed("c", "root", 3)];
        let open = |user: &str, resume: Option<&str>| Login {
            machine: "m".into(),
            name: "studio".into(),
            user: user.into(),
            resume: resume.map(str::to_owned),
        };
        let found = |open| left_open(&mut there(), &open).map(|t| t.session);
        assert_eq!(found(open("ada", None)).as_deref(), Some("b"));
        assert_eq!(found(open("ada", Some("a"))).as_deref(), Some("a"));
        assert_eq!(found(open("ada", Some("gone"))).as_deref(), Some("b"));
        assert_eq!(found(open("sam", None)), None);
    }

    #[test]
    fn finds_the_last_words() {
        assert_eq!(last_line("one\r\n  \u{7}two words \r\n\r\n").as_deref(), Some("two words"));
        assert_eq!(last_line(" \r\n"), None);
    }
}
