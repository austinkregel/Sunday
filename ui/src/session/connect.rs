//! `sunday-ui connect <slot>`: a session from its start. Rebase's and a game's are in program.rs. A
//! terminal's is this until there is something to show. Home
//! keeps the screen meanwhile, and says what went wrong if nothing comes of it.
//!
//! It opens the terminal, or finds the one that was left open, lets go of it again, switches
//! to the session's console, and then Cage takes its place, with `sunday-ui terminal` inside.
//! Cage can't be started before: it waits for its console to be the one showing.

use std::os::unix::process::CommandExt;
use std::process::Command;

use sunday_kit::terminal::{self, Which, Wish};

use super::control::{self, Control};
use super::link::mailbox;
use super::{Login, Open, Report, State, console, program, socket};
use crate::account::Access;
use crate::threads::AbortOnPanic;

/// What the next program is given: the descriptor of Home's connection, and the `Report`.
pub const HOME_VAR: &str = "SUNDAY_HOME_FD";
pub const REPORT_VAR: &str = "SUNDAY_SESSION";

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
        open @ (Open::Rebase | Open::Game(_)) => return program::run(slot, listener, home, open),
    };
    log::info!("terminal on {} as {}", login.name, login.user);
    let access = access();

    let (orders, mailbox) = mailbox();
    let report = Report { open: Open::Terminal(login.clone()), started: None, state: State::Connecting, unsaved: Vec::new() };
    let control = Control::start(listener, Some(home), report, move |order| orders.send(Wish::from(order)));
    // The one asked for, if it is there, else the last one left open, else a new one.
    // Those in Rebase's tabs are Rebase's.
    let which = terminal::kept(&access.state_directory).map(|kept| Which::LeftOpen { asked: login.resume.clone(), kept });
    let opened = match which.and_then(|which| terminal::connect(&access, &login.place(), &which, &mailbox)) {
        Ok(Some(opened)) => opened.terminal,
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
