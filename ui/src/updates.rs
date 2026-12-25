//! Sunday's own updates (docs/decisions.md D41, D50). systemd's updater looks for a newer version
//! once a day, or when the guard is asked, and downloads it. This follows it without having any
//! part in it: systemd says over D-Bus whether it runs and how far it is, and
//! `sunday-update-state` writes down how it ended, and whether a newer version waits for a restart.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::{fs, thread};

use iced::futures::channel::mpsc::{self, UnboundedSender, unbounded};
use iced::futures::future::{Either, select};
use iced::futures::{Stream, StreamExt, stream};
use jiff::Timestamp;
use sunday_kit::environment::required;
use zbus::message::Type;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant};

use crate::threads::AbortOnPanic;

const SYSTEMD: &str = "org.freedesktop.systemd1";
const SYSTEMD_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";
const UNIT: &str = "org.freedesktop.systemd1.Unit";
const SERVICE: &str = "org.freedesktop.systemd1.Service";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// systemd-sysupdate-update.service, as systemd writes it in an object path.
const UPDATER: &str = "/org/freedesktop/systemd1/unit/systemd_2dsysupdate_2dupdate_2eservice";

/// How things stand, as far as the device knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// The updater runs, and this is what it says that it does. It says nothing at first.
    pub running: Option<String>,
    pub outcome: Outcome,
}

/// What `sunday-update-state` wrote down.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// When the last check since the start of the device ended.
    pub checked: Option<Timestamp>,
    pub failed: Option<String>,
    /// The newer version that the next restart starts.
    pub waiting: Option<String>,
    /// A newer version that didn't start in any of its tries.
    pub broken: Option<String>,
}

impl Outcome {
    /// Without the file, nothing is known yet: the device has just started.
    fn read(run: &Path) -> Result<Outcome, String> {
        let file = run.join("sunday-update/state");
        let text = match fs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Outcome::default()),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        let mut outcome = Outcome::default();
        for line in text.lines() {
            let wrong = || format!("{} has {line:?}, which says nothing about updates", file.display());
            let (name, value) = line.split_once('=').ok_or_else(wrong)?;
            match name {
                "checked" => outcome.checked = Some(value.parse().ok().and_then(|at| Timestamp::from_second(at).ok()).ok_or_else(wrong)?),
                "failed" => outcome.failed = Some(value.to_owned()),
                "waiting" => outcome.waiting = Some(value.to_owned()),
                "broken" => outcome.broken = Some(value.to_owned()),
                _ => return Err(wrong()),
            }
        }
        Ok(outcome)
    }
}

/// What the row in Settings says and offers.
#[derive(Debug, PartialEq, Eq)]
pub enum Now<'a> {
    /// Since the device was started, nobody has looked.
    Unchecked,
    /// What the updater says that it does, if it says.
    Running(&'a str),
    /// This version starts at the next restart.
    Waiting(&'a str),
    /// The check didn't work, or can't be asked for.
    Failed(&'a str),
    /// This version didn't start, so the one before it runs.
    Broken(&'a str),
    /// There was nothing newer then.
    Newest(Timestamp),
}

/// The model's part: what was heard, and what was asked for.
#[derive(Debug, Default)]
pub struct Updates {
    state: State,
    /// The guard was asked to start the updater, and it hasn't been seen running since.
    asked: bool,
    /// Why it couldn't be asked, or what it did can't be known.
    problem: Option<String>,
}

impl Updates {
    pub fn hear(&mut self, heard: Result<State, String>) {
        match heard {
            Ok(state) => {
                // It can be over before anybody saw it run.
                self.asked &= state.running.is_none() && state.outcome == self.state.outcome;
                if !self.asked {
                    self.problem = None;
                }
                self.state = state;
            }
            Err(why) => self.failed(why),
        }
    }

    pub fn ask(&mut self) {
        (self.asked, self.problem) = (true, None);
    }

    pub fn failed(&mut self, why: String) {
        (self.asked, self.problem) = (false, Some(why));
    }

    /// The guard has ended. If the updater runs by now, that is seen anyway.
    pub fn guard_gone(&mut self, why: &str) {
        if self.asked {
            self.failed(format!("Sunday's guard ended before the check began: {why}"));
        }
    }

    pub fn now(&self) -> Now<'_> {
        let outcome = &self.state.outcome;
        if let Some(does) = &self.state.running {
            Now::Running(does)
        } else if self.asked {
            Now::Running("")
        } else if let Some(version) = &outcome.waiting {
            Now::Waiting(version)
        } else if let Some(why) = self.problem.as_ref().or(outcome.failed.as_ref()) {
            Now::Failed(why)
        } else if let Some(version) = &outcome.broken {
            Now::Broken(version)
        } else {
            outcome.checked.map_or(Now::Unchecked, Now::Newest)
        }
    }
}

/// Starts the thread and returns what it sees: how things stand, or why that can't be known.
pub fn start() -> impl Stream<Item = Result<State, String>> + use<> {
    let (events, stream) = unbounded();
    let run = PathBuf::from(required("SUNDAY_RUN"));
    thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            async_io::block_on(async {
                let bus = Connection::system().await.unwrap_or_else(|e| panic!("cannot reach the system D-Bus: {e}"));
                let ended = watch(bus, &run, &events).await;
                panic!("cannot follow updates over D-Bus: {ended}");
            })
        })
        .expect("cannot start the thread for updates");
    stream
}

/// Runs until the bus goes away.
async fn watch(bus: Connection, run: &Path, events: &UnboundedSender<Result<State, String>>) -> zbus::Error {
    match follow(bus, run, events).await {
        Ok(()) => zbus::Error::Failure("the connection to D-Bus has ended".to_owned()),
        Err(e) => e,
    }
}

async fn follow(bus: Connection, run: &Path, events: &UnboundedSender<Result<State, String>>) -> zbus::Result<()> {
    let changed = MatchRule::builder().msg_type(Type::Signal).sender(SYSTEMD).path(UPDATER).interface(PROPERTIES).member("PropertiesChanged").build()?;
    // After each start systemd is done with. `sunday-update-state` runs once like that, and a unit
    // that systemd has just loaded says nothing of its first change.
    let done = MatchRule::builder().msg_type(Type::Signal).sender(SYSTEMD).path(SYSTEMD_PATH).interface(MANAGER).member("JobRemoved").build()?;
    let mut signals = stream::select(MessageStream::for_match_rule(changed, &bus, None).await?, MessageStream::for_match_rule(done, &bus, None).await?);
    // Without it, systemd sends no signals.
    if let Err(e) = bus.call_method(Some(SYSTEMD), SYSTEMD_PATH, Some(MANAGER), "Subscribe", &()).await {
        log::error!("systemd doesn't say how updates go: {e}");
        let _ = events.unbounded_send(Err(format!("systemd doesn't say how updates go: {e}")));
    }
    // As for Wi-Fi: one half only empties the queue of signals.
    let (mut something, mut changes) = mpsc::channel(1);
    let drain = Box::pin(async move {
        while let Some(signal) = signals.next().await {
            signal?;
            let _ = something.try_send(());
        }
        Ok(())
    });
    let tell = Box::pin(async {
        let mut told = None;
        loop {
            let state = read(&bus, run).await;
            if told.as_ref() != Some(&state) {
                if let Err(why) = &state {
                    log::error!("updates: {why}");
                }
                // The screen only goes away when the program ends.
                let _ = events.unbounded_send(state.clone());
                told = Some(state);
            }
            if changes.next().await.is_none() {
                return;
            }
        }
    });
    match select(drain, tell).await {
        Either::Left((ended, _)) => ended,
        Either::Right(((), drain)) => drain.await,
    }
}

async fn read(bus: &Connection, run: &Path) -> Result<State, String> {
    let ask = async |interface: &str, name: &str| -> zbus::Result<String> {
        let answer = bus.call_method(Some(SYSTEMD), UPDATER, Some(PROPERTIES), "Get", &(interface, name)).await?;
        answer.body().deserialize::<OwnedVariant>()?.try_into()
    };
    let from_systemd = async {
        // What it did last stays there after it has ended.
        Ok(match ask(UNIT, "ActiveState").await?.as_str() {
            "inactive" | "failed" => None,
            _ => Some(ask(SERVICE, "StatusText").await?),
        })
    };
    let running = from_systemd.await.map_err(|e: zbus::Error| format!("systemd doesn't say how updates go: {e}"))?;
    // Read last: it is written before the updater counts as ended.
    Ok(State { running, outcome: Outcome::read(run)? })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::time::Duration;

    use iced::futures::channel::mpsc::UnboundedReceiver;

    use crate::fake_updater::FakeUpdater;
    use crate::testing::{Bus, temporary_directory};

    pub fn waiting(version: &str) -> State {
        State { running: None, outcome: Outcome { waiting: Some(version.to_owned()), ..Outcome::default() } }
    }

    pub fn running(does: &str) -> State {
        State { running: Some(does.to_owned()), outcome: Outcome::default() }
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).unwrap()
    }

    async fn soon(events: &mut UnboundedReceiver<Result<State, String>>) -> Result<State, String> {
        let late = async {
            async_io::Timer::after(Duration::from_secs(10)).await;
            panic!("nothing was heard for 10 seconds");
        };
        select(events.next(), Box::pin(late)).await.factor_first().0.expect("the thread goes on")
    }

    #[test]
    fn follows_the_updater() {
        async_io::block_on(async {
            let bus = Bus::start("updates-follow");
            let run = temporary_directory("updates-follow-run");
            let theirs = bus.connect().await;
            let updater = FakeUpdater::start(&theirs, &run).await.unwrap();
            let ours = bus.connect().await;
            let (sender, mut events) = unbounded();
            let also = run.clone();
            thread::spawn(move || async_io::block_on(watch(ours, &also, &sender)));
            assert_eq!(soon(&mut events).await, Ok(State::default()));
            updater.does("").await.unwrap();
            assert_eq!(soon(&mut events).await, Ok(running("")));
            updater.does("Updating to 'v9.9.9' (40% complete).").await.unwrap();
            assert_eq!(soon(&mut events).await, Ok(running("Updating to 'v9.9.9' (40% complete).")));
            updater.ends("checked=1766620800\nwaiting=v9.9.9\n").await.unwrap();
            let outcome = Outcome { checked: Some(at(1_766_620_800)), waiting: Some("v9.9.9".into()), ..Outcome::default() };
            assert_eq!(soon(&mut events).await, Ok(State { running: None, outcome }));
            updater.ends("checked=soon\n").await.unwrap();
            assert!(soon(&mut events).await.unwrap_err().contains("checked=soon"), "it doesn't guess");
        });
    }

    #[test]
    fn says_so_without_systemd() {
        async_io::block_on(async {
            let bus = Bus::start("updates-alone");
            let ours = bus.connect().await;
            let (sender, mut events) = unbounded();
            thread::spawn(move || async_io::block_on(watch(ours, Path::new("/nowhere"), &sender)));
            assert!(soon(&mut events).await.unwrap_err().starts_with("systemd doesn't say how updates go: "));
        });
    }

    #[test]
    fn reads_what_was_written_down() {
        let run = temporary_directory("updates-read");
        assert_eq!(Outcome::read(&run), Ok(Outcome::default()), "nothing yet");
        fs::create_dir(run.join("sunday-update")).unwrap();
        fs::write(run.join("sunday-update/state"), "checked=1766620800\nfailed=code=404\nbroken=v2\n").unwrap();
        let outcome = Outcome { checked: Some(at(1_766_620_800)), failed: Some("code=404".into()), waiting: None, broken: Some("v2".into()) };
        assert_eq!(Outcome::read(&run), Ok(outcome));
        for wrong in ["v2", "ready=v2"] {
            fs::write(run.join("sunday-update/state"), wrong).unwrap();
            assert!(Outcome::read(&run).unwrap_err().contains(wrong));
        }
    }

    #[test]
    fn what_was_asked_for_shows_until_it_is_over() {
        let mut updates = Updates::default();
        assert_eq!(updates.now(), Now::Unchecked);
        updates.ask();
        assert_eq!(updates.now(), Now::Running(""));
        updates.hear(Ok(State::default()));
        assert_eq!(updates.now(), Now::Running(""), "nothing has happened yet");
        updates.hear(Ok(running("Making room.")));
        assert_eq!(updates.now(), Now::Running("Making room."));
        let checked = |seconds| Outcome { checked: Some(at(seconds)), ..Outcome::default() };
        updates.hear(Ok(State { running: None, outcome: checked(100) }));
        assert_eq!(updates.now(), Now::Newest(at(100)));
        // It ends before anybody has seen it run.
        updates.ask();
        updates.hear(Ok(State { running: None, outcome: checked(200) }));
        assert_eq!(updates.now(), Now::Newest(at(200)));
    }

    #[test]
    fn a_version_that_waits_comes_first() {
        let mut updates = Updates::default();
        let mut state = waiting("v2");
        state.outcome.failed = Some("no answer".into());
        updates.hear(Ok(state.clone()));
        assert_eq!(updates.now(), Now::Waiting("v2"));
        (state.outcome.waiting, state.outcome.broken) = (None, Some("v2".into()));
        updates.hear(Ok(state.clone()));
        assert_eq!(updates.now(), Now::Failed("no answer"));
        state.outcome.failed = None;
        updates.hear(Ok(state));
        assert_eq!(updates.now(), Now::Broken("v2"));
    }

    #[test]
    fn a_guard_that_ends_matters_only_until_it_runs() {
        let mut updates = Updates::default();
        updates.guard_gone("it ended");
        assert_eq!(updates.now(), Now::Unchecked);
        updates.ask();
        updates.guard_gone("it ended");
        assert_eq!(updates.now(), Now::Failed("Sunday's guard ended before the check began: it ended"));
        updates.ask();
        updates.hear(Ok(running("")));
        updates.guard_gone("it ended");
        assert_eq!(updates.now(), Now::Running(""));
    }
}
