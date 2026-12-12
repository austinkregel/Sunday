//! `sunday-ui connect <slot>`: what a session is until there is something to show. Home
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
use super::remote::{About, Access, Listed};
use super::{Open, Order, Report, State, console, socket};
use crate::worker::AbortOnPanic;

/// What the next program is given: the descriptor of Home's connection, and the `Report`.
pub const HOME_VAR: &str = "SUNDAY_HOME_FD";
pub const REPORT_VAR: &str = "SUNDAY_SESSION";

/// How long the machine has to answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
const LIST: &str = "open terminals";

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
    log::info!("terminal on {} as {}", open.name, open.user);
    let access = access();

    let (orders, mailbox) = mailbox();
    let report = Report { open: open.clone(), started: None, state: State::Connecting };
    let control = Control::start(listener, Some(home), report, move |order| orders.send(order), |_| {});
    let opened = match connect(&access, &open, &mailbox) {
        Ok(Some(opened)) => opened,
        Ok(None) => return control.state(State::Finished),
        Err(why) => return control.state(State::Failed { why }),
    };
    control.report(|report| {
        report.open.resume = Some(opened.session);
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
pub(super) fn connect(access: &Access, open: &Open, orders: &Mailbox<Order>) -> Result<Option<Listed>, String> {
    let host = access.server.host();
    let cookie = access.cookie().ok_or("you are signed out")?;
    let mut link = match Link::connect(&access.server, &cookie) {
        Ok(link) => link,
        Err(ConnectError::SignedOut) => return Err("you are signed out".to_owned()),
        Err(ConnectError::Failed(why)) => return Err(format!("{host} can't be reached: {why}")),
    };
    let until = Instant::now() + ANSWER_WITHIN;
    link.send("shell_list", json!({ "clientId": open.machine, "requestId": LIST }))?;
    let mut found = None;
    let mut started = None;
    loop {
        let said = match link.next(orders, Some(until))? {
            Next::Said(said) => said,
            Next::Time => return Err(format!("{} doesn't answer", open.name)),
            // Any order means that the person doesn't want it any more.
            Next::Woken => {
                if orders.take().is_none() {
                    continue;
                }
                if let Some(Listed { session, .. }) = &started {
                    link.send("shell_close", json!({ "session": session }))?;
                }
                return Ok(None);
            }
        };
        match About::read(&said)? {
            About::List { request, terminals } if request == LIST => match left_open(terminals?, open) {
                Some(listed) => {
                    log::info!("going back to the terminal opened at {}", at(listed.started));
                    link.send("shell_attach", json!({ "clientId": open.machine, "session": listed.session, "offset": 0 }))?;
                    found = Some(listed);
                }
                None => link.send("shell_start", json!({ "clientId": open.machine, "user": open.user }))?,
            },
            About::Started { session, machine, user } if machine == open.machine => {
                if user.as_deref() != Some(&open.user) {
                    // It ignored the account, so this is a shell of the agent's own, as root.
                    link.send("shell_close", json!({ "session": session }))?;
                    return Err(format!("{host} can't open login terminals; it needs an update"));
                }
                started = Some(Listed { session, user: open.user.clone(), started: Timestamp::now().as_millisecond() });
            }
            About::Attached { session, user, .. } => {
                let Some(listed) = found.take().or(started.take()).filter(|l| l.session == session) else { continue };
                if user != open.user {
                    return Err(format!("{} opened a terminal for {user}", open.name));
                }
                // The next program attaches to it again.
                link.send("shell_detach", json!({ "session": session }))?;
                let wanted = detached(&mut link, orders, until, &session)?;
                return Ok(wanted.then_some(listed));
            }
            About::Closed { reason, .. } => return Err(reason),
            About::Refused { message, .. } => return Err(message),
            About::Forbidden(why) => return Err(why),
            _ => {}
        }
    }
}

/// Waits until the machine has been told, so that it isn't told after the next program has
/// attached. False when Home has changed its mind meanwhile.
fn detached(link: &mut Link, orders: &Mailbox<Order>, until: Instant, wanted: &str) -> Result<bool, String> {
    loop {
        match link.next(orders, Some(until))? {
            Next::Said(said) => {
                if matches!(About::read(&said)?, About::Detached { session, .. } if session == wanted) {
                    return Ok(orders.take().is_none());
                }
            }
            Next::Woken => {
                if orders.take().is_some() {
                    return Ok(false);
                }
            }
            Next::Time => return Err("the server doesn't answer".to_owned()),
        }
    }
}

/// The terminal a person would want back: the one asked for, or else the last one they
/// opened there for the same account.
fn left_open(mut terminals: Vec<Listed>, open: &Open) -> Option<Listed> {
    let asked_for = terminals.iter().position(|t| Some(&t.session) == open.resume.as_ref());
    match asked_for {
        Some(at) => Some(terminals.swap_remove(at)),
        None => terminals.into_iter().filter(|t| t.user == open.user).max_by_key(|t| t.started),
    }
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
        let open = |user: &str, resume: Option<&str>| Open {
            machine: "m".into(),
            name: "studio".into(),
            user: user.into(),
            resume: resume.map(str::to_owned),
        };
        let found = |open| left_open(there(), &open).map(|t| t.session);
        assert_eq!(found(open("ada", None)).as_deref(), Some("b"));
        assert_eq!(found(open("ada", Some("a"))).as_deref(), Some("a"));
        assert_eq!(found(open("ada", Some("gone"))).as_deref(), Some("b"));
        assert_eq!(found(open("sam", None)), None);
    }
}
