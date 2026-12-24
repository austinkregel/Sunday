//! Programs that know nothing of sessions, as sessions: Rebase (docs/decisions.md D29), and
//! Moonlight streaming a game (D38). This program stays as the parent, starts Cage with the
//! program inside, and talks to Home.
//!
//! The way back to Home from either is to show Home's console, which leaves them as they are.
//! Rebase says which files have changes that aren't saved, and Home hears that from this
//! program.

use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use jiff::Timestamp;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal, set_parent_process_death_signal};
use sunday_kit::unsaved;

use super::control::Control;
use super::{Open, Order, Report, State, console, key};
use crate::moonlight::{self, Moonlight};
use crate::sound;
use crate::threads::AbortOnPanic;

const REBASE: &str = "rebase";
/// How long it has to end once it is asked to.
const ENDS_WITHIN: Duration = Duration::from_secs(5);

/// Runs it to its end. Home hears how that was.
pub fn run(slot: u8, listener: UnixListener, home: UnixStream, open: Open) {
    let mut cage = Command::new("cage");
    cage.args(["-s", "--"]);
    let says_unsaved = match &open {
        Open::Rebase => {
            cage.arg(REBASE);
            true
        }
        Open::Game(stream) => {
            let moonlight = Moonlight::new(stream.keys.clone(), stream.sunshine.clone());
            cage.arg(moonlight::PROGRAM).args(moonlight.stream(&stream.app));
            // The card whose volume Home sets. A game can go on without its sound.
            match sound::card() {
                Ok(card) => _ = cage.env(sound::CARD_VAR, card.to_string()),
                Err(why) => log::error!("a game without sound: {why}"),
            }
            false
        }
        Open::Terminal(_) => unreachable!("connect.rs opens terminals"),
    };
    let show = || console::show(slot).map_err(|e| format!("Sunday can't switch to {}: {e}", key(slot)));
    follow(open, cage, says_unsaved, show, listener, Some(home));
}

/// `show` puts the session's console on the screen, which Cage waits for. `says_unsaved`: the
/// program says which files aren't saved.
fn follow(open: Open, mut cage: Command, says_unsaved: bool, show: impl FnOnce() -> Result<(), String>, listener: UnixListener, home: Option<UnixStream>) {
    let what = open.name().to_owned();
    let stage = Arc::new(Stage { what: what.clone(), ..Stage::default() });
    let report = Report { open, started: None, state: State::Connecting, unsaved: Vec::new() };
    let ordered = stage.clone();
    let control = Arc::new(Control::start(listener, home, report, move |order| ordered.hear(&order)));
    if let Err(why) = show() {
        return control.state(State::Failed { why });
    }
    let unsaved = if says_unsaved { unsaved::listen(&mut cage).map(Some) } else { Ok(None) };
    let started = unsaved.and_then(|unsaved| Ok((unsaved, start(&mut cage)?)));
    let (unsaved, mut child) = match started {
        Ok(started) => started,
        Err(e) => return control.state(State::Failed { why: format!("Sunday can't start its screen: {e}") }),
    };
    // It holds the other end of what the program says.
    drop(cage);
    stage.begins(&child);
    control.report(|report| {
        report.started = Some(Timestamp::now().as_millisecond());
        report.state = State::Connected;
    });
    if let Some(unsaved) = unsaved {
        let told = control.clone();
        thread::spawn(move || {
            let _guard = AbortOnPanic;
            for names in unsaved {
                told.report(|report| report.unsaved = names);
            }
        });
    }
    let status = child.wait().expect("a child of this program can be waited for");
    log::info!("{what} ended: {status}");
    // Cage ends as the program in it did. One that was told to end may complain about it.
    control.state(if status.success() || stage.was_told() {
        State::Finished
    } else {
        State::Ended { why: "it stopped unexpectedly".to_owned() }
    });
}

/// Without this program Home couldn't reach it, so it ends too then.
fn start(cage: &mut Command) -> std::io::Result<Child> {
    // SAFETY: between fork and exec, this makes one system call and allocates nothing.
    unsafe { cage.pre_exec(|| Ok(set_parent_process_death_signal(Some(Signal::TERM))?)) };
    cage.spawn()
}

/// The program that runs, and whether Home has told it to end, which can come first.
#[derive(Default)]
struct Stage {
    what: String,
    now: Mutex<(Option<Arc<OwnedFd>>, bool)>,
}

impl Stage {
    fn begins(&self, child: &Child) {
        let process = pidfd_open(Pid::from_child(child), PidfdFlags::empty()).expect("a child of this program is there until it is waited for");
        let mut stage = self.now.lock().expect("no thread panics with it");
        stage.0 = Some(Arc::new(process));
        if stage.1 {
            end(stage.0.clone(), &self.what);
        }
    }

    fn hear(&self, order: &Order) {
        match order {
            Order::End | Order::Close => {
                let mut stage = self.now.lock().expect("no thread panics with it");
                if !std::mem::replace(&mut stage.1, true) {
                    end(stage.0.clone(), &self.what);
                }
            }
            Order::Open(_) | Order::Hello => {}
        }
    }

    fn was_told(&self) -> bool {
        self.now.lock().expect("no thread panics with it").1
    }
}

/// Asks it to end, and ends it if it doesn't.
fn end(process: Option<Arc<OwnedFd>>, what: &str) {
    let Some(process) = process else { return };
    let what = what.to_owned();
    // These fail only when it has ended already.
    let _ = pidfd_send_signal(&*process, Signal::TERM);
    thread::spawn(move || {
        let _guard = AbortOnPanic;
        thread::sleep(ENDS_WITHIN);
        if pidfd_send_signal(&*process, Signal::KILL).is_ok() {
            log::warn!("{what} didn't end when asked to, and was ended");
        }
    });
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::time::Instant;

    use sunday_kit::testing::temporary_directory;

    use super::*;
    use crate::session::say;

    /// Plays Home to a session with a shell script for Rebase.
    struct Home {
        line: UnixStream,
        reports: std::io::Lines<BufReader<UnixStream>>,
    }

    impl Home {
        fn new(name: &str, script: &str, show: impl FnOnce() -> Result<(), String> + Send + 'static) -> Home {
            let listener = UnixListener::bind(temporary_directory(name).join("home")).expect("a socket");
            let (line, theirs) = UnixStream::pair().expect("two ends");
            line.set_read_timeout(Some(Duration::from_secs(3))).expect("a limit");
            let mut shell = Command::new("sh");
            shell.args(["-c", script]);
            thread::spawn(move || follow(Open::Rebase, shell, true, show, listener, Some(theirs)));
            let reports = BufReader::new(line.try_clone().expect("a second handle")).lines();
            Home { line, reports }
        }

        fn hear(&mut self) -> Report {
            let line = self.reports.next().expect("another report").expect("in time");
            serde_json::from_str(&line).expect("a report")
        }

        fn next(&mut self) -> State {
            let report = self.hear();
            assert_eq!((report.open, report.started.is_some()), (Open::Rebase, !matches!(report.state, State::Connecting | State::Failed { .. })));
            report.state
        }

        fn runs(&mut self) {
            assert_eq!((self.next(), self.next()), (State::Connecting, State::Connected));
        }
    }

    #[test]
    fn it_ends_by_itself() {
        let mut home = Home::new("rebase-quit", "exit 0", || Ok(()));
        home.runs();
        assert_eq!(home.next(), State::Finished);
        let mut home = Home::new("rebase-crash", "exit 101", || Ok(()));
        home.runs();
        assert!(matches!(home.next(), State::Ended { .. }));
    }

    #[test]
    fn home_hears_what_is_not_saved() {
        let script = r#"for names in '["a.txt","b"]' '[]'; do echo "$names" > /dev/fd/$SUNDAY_UNSAVED_FD; done; exec sleep 60"#;
        let mut home = Home::new("rebase-unsaved", script, || Ok(()));
        home.runs();
        assert_eq!(home.hear().unsaved, ["a.txt", "b"]);
        let report = home.hear();
        assert!(report.unsaved.is_empty() && report.state == State::Connected);
        say(&home.line, &Order::End).expect("it listens");
        assert_eq!(home.next(), State::Finished);
    }

    #[test]
    fn home_ends_it() {
        for order in [Order::End, Order::Close] {
            let mut home = Home::new("rebase-end", "exec sleep 60", || Ok(()));
            home.runs();
            let before = Instant::now();
            say(&home.line, &order).expect("it listens");
            assert_eq!(home.next(), State::Finished, "that isn't a crash");
            assert!(before.elapsed() < ENDS_WITHIN);
        }
    }

    #[test]
    fn home_can_change_its_mind_before_it_runs() {
        let (go, wait) = std::sync::mpsc::channel();
        let mut home = Home::new("rebase-early", "exec sleep 60", move || {
            wait.recv().expect("the test says when");
            Ok(())
        });
        assert_eq!(home.next(), State::Connecting);
        say(&home.line, &Order::Close).expect("it listens");
        thread::sleep(Duration::from_millis(100));
        go.send(()).expect("it waits");
        assert_eq!((home.next(), home.next()), (State::Connected, State::Finished));
    }

    /// A game is followed the same way, without a pipe for what isn't saved.
    #[test]
    fn a_game_is_followed_too() {
        let stream = crate::session::Stream {
            machine: "studio".into(),
            name: "studio".into(),
            sunshine: sunday_kit::server::Sunshine { address: "192.168.1.20".into(), port: 47989 },
            app: "Desktop".into(),
            keys: "/k".into(),
        };
        let listener = UnixListener::bind(temporary_directory("game-follow").join("home")).expect("a socket");
        let (line, theirs) = UnixStream::pair().expect("two ends");
        line.set_read_timeout(Some(Duration::from_secs(3))).expect("a limit");
        let mut shell = Command::new("sh");
        shell.args(["-c", r#"[ -z "$SUNDAY_UNSAVED_FD" ] || exit 9; exit 0"#]);
        let open = Open::Game(stream);
        let followed = open.clone();
        thread::spawn(move || follow(followed, shell, false, || Ok(()), listener, Some(theirs)));
        let reports: Vec<Report> = BufReader::new(line).lines().take(3).map(|line| serde_json::from_str(&line.expect("in time")).expect("a report")).collect();
        assert!(reports.iter().all(|report| report.open == open));
        let states: Vec<State> = reports.into_iter().map(|report| report.state).collect();
        assert_eq!(states, [State::Connecting, State::Connected, State::Finished]);
    }

    #[test]
    fn a_hidden_console_is_said() {
        let mut home = Home::new("rebase-hidden", "exit 0", || Err("no such console".to_owned()));
        assert_eq!(home.next(), State::Connecting);
        assert_eq!(home.next(), State::Failed { why: "no such console".into() });
    }
}
