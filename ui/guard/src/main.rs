//! sunday-guard: the lock, sleep, switching off, and the keys for power and brightness
//! (docs/decisions.md D30). It runs as root, because the kernel and logind let nobody else do
//! these things, and does nothing else. Home tells it what the person wants (lib.rs). A powerwash
//! request and the diagnostics report it has systemd run (units.rs).
//!
//! STATE_DIRECTORY/lock-after holds the seconds without use after which it locks, once
//! somebody has chosen (lib.rs, LOCK_CHOICES). STATE_DIRECTORY/sleep-after likewise holds the
//! seconds after which it sleeps by itself, or "never" (SLEEP_CHOICES, D56). What it knows of the lock is in two files, so
//! that ending it never unlocks anything:
//!   STATE_DIRECTORY/owned      somebody is signed in; kept when the device is off
//!   RUNTIME/unlocked           since the device was started, that person has shown themselves
//! With the first and without the second, the device is locked.

mod console;
mod input;
mod power;
mod watch;

use std::fmt::Display;
use std::fs;
use std::io::{self, BufRead, BufReader};
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixDatagram, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use sunday_guard::backlight::{self, Backlight};
use sunday_guard::battery::{self, Battery, Reading};
use sunday_guard::{LOCK_CHOICES, LOCKS_FIRST, SLEEP_CHOICES, SLEEPS_FIRST, Say, announce_end, say, units};

use console::Consoles;
use power::Power;
use watch::{Act, Heard, Job, Watch};

/// systemd hands over the socket as the first descriptor after the standard ones
/// (sd_listen_fds(3)).
const SOCKET: RawFd = 3;
const RUN: &str = "/run";
const RUNTIME: &str = "/run/sunday-guard";
/// The kernel asks the battery anew only once a second, and nothing here is in a hurry.
const LOOK_AT_BATTERY: Duration = Duration::from_secs(5);

/// The Home that is connected. A new one takes the place of the one before.
type Home = Arc<Mutex<Option<UnixStream>>>;

struct Guard {
    consoles: Consoles,
    power: Power,
    /// None on a device without a built-in screen.
    backlight: Option<Backlight>,
    owned: PathBuf,
    unlocked: PathBuf,
    /// After how many seconds without use it locks, once somebody has chosen.
    lock_after: PathBuf,
    /// The same for sleeping by itself.
    sleep_after: PathBuf,
    home: Home,
    /// How what runs on its own is heard.
    heard: Sender<Heard>,
}

fn main() {
    env_logger::init();
    if std::env::var("LISTEN_FDS").as_deref() != Ok("1") {
        panic!("sunday-guard is started by systemd, through its socket");
    }
    // SAFETY: systemd handed this descriptor to this program, and nothing else here knows of it.
    let listener: UnixListener = unsafe { OwnedFd::from_raw_fd(SOCKET) }.into();
    let state = std::env::var_os("STATE_DIRECTORY").expect("STATE_DIRECTORY must be set");

    let home = Home::default();
    let (heard, news) = mpsc::channel();
    let mut guard = Guard {
        consoles: Consoles::open().unwrap_or_else(|e| panic!("cannot open the consoles: {e}")),
        power: Power::connect().unwrap_or_else(|e| panic!("cannot talk to logind: {e}")),
        backlight: None,
        owned: Path::new(&state).join("owned"),
        unlocked: Path::new(RUNTIME).join("unlocked"),
        lock_after: Path::new(&state).join("lock-after"),
        sleep_after: Path::new(&state).join("sleep-after"),
        home: home.clone(),
        heard: heard.clone(),
    };
    let locks_after = locks_after(&guard.lock_after);
    let sleeps_after = sleeps_after(&guard.sleep_after);
    let owned = guard.owned.exists();
    let locked = owned && !guard.unlocked.exists();
    log::info!("{}", if locked { "locked" } else { "not locked" });

    let asleep = guard.power.listen().unwrap_or_else(|e| panic!("cannot listen to logind: {e}"));
    work("logind", &heard, move |heard| asleep(&heard));
    work("input", &heard, |heard| input::run(&heard));
    work("battery", &heard, |heard| -> io::Result<()> { watch_battery(&heard) });
    work("homes", &heard, move |heard| accept(&listener, &home, &heard));

    let mut watch = Watch::new(owned, locked, locks_after, sleeps_after, Instant::now());
    if locked && let Err(e) = guard.consoles.hold_home() {
        panic!("cannot lock: {e}");
    }
    // The guard before this one may have ended while the screen was dark.
    guard.act(Act::Light(true));
    guard.act(Act::Announce(None));
    ready().unwrap_or_else(|e| panic!("cannot tell systemd that it is ready: {e}"));
    loop {
        let left = watch.next().map(|at| at.saturating_duration_since(Instant::now()));
        // There is always a sender, so the channel can't end.
        let acts = match news.recv_timeout(left.unwrap_or(Duration::from_secs(3600))) {
            Ok(heard) => watch.hear(heard, Instant::now()),
            Err(RecvTimeoutError::Timeout) => watch.tick(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => unreachable!("main holds a sender"),
        };
        for act in acts {
            let failed = act == Act::Lock;
            if !guard.act(act) && failed {
                for act in watch.hear(Heard::NotLocked, Instant::now()) {
                    guard.act(act);
                }
                break;
            }
        }
    }
}

/// The time to lock after that was chosen, or the first one. Anything else in the file stops the
/// guard: it was written by nobody else.
fn locks_after(file: &Path) -> u32 {
    match fs::read_to_string(file) {
        Ok(text) => match text.trim().parse() {
            Ok(seconds) if LOCK_CHOICES.contains(&seconds) => seconds,
            _ => panic!("{} holds {text:?}, not one of the times to lock after", file.display()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => LOCKS_FIRST,
        Err(e) => panic!("cannot read {}: {e}", file.display()),
    }
}

/// The time to sleep after that was chosen, or the first one. As for `locks_after`.
fn sleeps_after(file: &Path) -> Option<u32> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return SLEEPS_FIRST,
        Err(e) => panic!("cannot read {}: {e}", file.display()),
    };
    let chosen = SLEEP_CHOICES.into_iter().find(|choice| written(*choice) == text.trim());
    chosen.unwrap_or_else(|| panic!("{} holds {text:?}, not one of the times to sleep after", file.display()))
}

/// How sleep-after holds a choice.
fn written(sleeps_after: Option<u32>) -> String {
    sleeps_after.map_or_else(|| "never".to_owned(), |seconds| seconds.to_string())
}

/// Says that what depends on the lock can start (sd_notify(3)).
fn ready() -> io::Result<()> {
    let systemd = std::env::var_os("NOTIFY_SOCKET").ok_or_else(|| io::Error::other("NOTIFY_SOCKET must be set"))?;
    UnixDatagram::unbound()?.send_to(b"READY=1", Path::new(&systemd)).map(drop)
}

/// Runs something that should never end. If it does, so does the guard, and systemd starts it
/// again, with the device locked or not as it was.
fn work<E: Display + 'static>(name: &'static str, heard: &Sender<Heard>, does: impl FnOnce(Sender<Heard>) -> Result<(), E> + Send + 'static) {
    let heard = heard.clone();
    thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            struct EndsAll;
            impl Drop for EndsAll {
                fn drop(&mut self) {
                    std::process::abort();
                }
            }
            let _ends_all = EndsAll;
            match does(heard) {
                Ok(()) => log::error!("{name} ended"),
                Err(e) => log::error!("{name}: {e}"),
            }
        })
        .unwrap_or_else(|e| panic!("cannot start a thread for {name}: {e}"));
}

/// Reports the battery from time to time. A reading can fail, as right after a sleep.
fn watch_battery(heard: &Sender<Heard>) -> ! {
    let mut failed = None;
    loop {
        let why = match read_battery() {
            Ok(Some(reading)) => {
                heard.send(Heard::Battery(reading)).expect("the guard listens as long as it runs");
                None
            }
            Ok(None) => None,
            Err(e) => Some(e.to_string()),
        };
        if let Some(why) = why.as_ref().filter(|_| why != failed) {
            log::error!("the battery: {why}");
        }
        failed = why;
        thread::sleep(LOOK_AT_BATTERY);
    }
}

fn read_battery() -> io::Result<Option<Reading>> {
    Battery::find(Path::new(battery::DIRECTORY)).and_then(|battery| battery.map(|battery| battery.read()).transpose())
}

fn accept(listener: &UnixListener, home: &Home, heard: &Sender<Heard>) -> io::Result<()> {
    loop {
        let (line, _) = listener.accept()?;
        let from = BufReader::new(line.try_clone()?);
        *home.lock().expect("no thread panics with it") = Some(line);
        let tell = |what| heard.send(what).expect("the guard listens as long as it runs");
        tell(Heard::Came);
        let heard = heard.clone();
        thread::spawn(move || {
            for line in from.lines().map_while(Result::ok) {
                match serde_json::from_str(&line) {
                    Ok(ask) => heard.send(Heard::Home(ask)).expect("the guard listens as long as it runs"),
                    Err(e) => log::error!("Home said {line:?}: {e}"),
                }
            }
        });
    }
}

impl Guard {
    /// Does it, or says on Home why not.
    fn act(&mut self, act: Act) -> bool {
        log::info!("{act:?}");
        // What nobody asked for, or can see for themselves, is only in the log.
        let what = match act {
            Act::Lock => Some("lock"),
            Act::Unlock => Some("unlock"),
            Act::Sleep => Some("go to sleep"),
            Act::Restart => Some("restart"),
            Act::PowerOff => Some("power off"),
            Act::LockAfter(_) => Some("keep the time to lock after"),
            Act::SleepAfter(_) => Some("keep the time to sleep after"),
            _ => None,
        };
        let shown = format!("{act:?}");
        let Err(why) = self.does(act) else { return true };
        log::error!("{shown}: {why}");
        if let Some(what) = what {
            self.say(&Say::Failed { what: what.to_owned(), why });
        }
        false
    }

    fn does(&mut self, act: Act) -> Result<(), String> {
        fn reason(e: impl Display) -> String {
            e.to_string()
        }
        match act {
            Act::Say(words) => {
                self.say(&words);
                Ok(())
            }
            Act::Announce(left) => announce_end(Path::new(RUN), left).map_err(reason),
            Act::Owned(true) => fs::write(&self.owned, "").map_err(reason),
            Act::Owned(false) => gone(&self.owned).map_err(reason),
            Act::LockAfter(seconds) => fs::write(&self.lock_after, seconds.to_string()).map_err(reason),
            Act::SleepAfter(after) => fs::write(&self.sleep_after, written(after)).map_err(reason),
            Act::Check => {
                self.check();
                Ok(())
            }
            Act::Lock => {
                // First, so that a guard that ends here comes back to a locked device.
                gone(&self.unlocked).map_err(reason)?;
                self.consoles.hold_home().map_err(|e| {
                    if let Err(e) = fs::write(&self.unlocked, "") {
                        log::error!("cannot write {}: {e}", self.unlocked.display());
                    }
                    reason(e)
                })
            }
            Act::Unlock => {
                self.consoles.release().map_err(reason)?;
                fs::write(&self.unlocked, "").map_err(reason)
            }
            Act::ShowHome => self.consoles.show_home().map_err(reason),
            Act::Light(on) => match self.backlight()? {
                Some(light) => light.light(on).map_err(reason),
                None => Ok(()),
            },
            Act::Brighter(up) => match self.backlight()? {
                Some(light) => light.step(up).map_err(reason),
                None => Ok(()),
            },
            Act::Sleep | Act::SleepByItself => self.power.sleep().map_err(reason),
            Act::LetSleep => {
                self.power.let_sleep();
                Ok(())
            }
            Act::HoldSleep => self.power.hold_sleep().map_err(reason),
            Act::Restart => self.power.restart().map_err(reason),
            Act::PowerOff => self.power.power_off().map_err(reason),
            Act::Run(job) => {
                self.run(job);
                Ok(())
            }
        }
    }

    /// What the watch needs to know before the device sleeps by itself. The battery may have
    /// been plugged in since it was last read, and systemd's timer starts the updater without
    /// a word to anybody here, so both are asked now.
    fn check(&self) {
        let found = match read_battery() {
            Ok(Some(reading)) => {
                self.tell(Heard::Battery(reading));
                units::running(&Job::ALL.map(Job::unit))
            }
            Ok(None) => Err("there is no battery any more".to_owned()),
            Err(e) => Err(format!("the battery: {e}")),
        };
        self.tell(Heard::Checked(found));
    }

    fn tell(&self, heard: Heard) {
        self.heard.send(heard).expect("the guard listens as long as it runs");
    }

    /// Waits for it beside the rest: a report takes a while.
    fn run(&self, job: Job) {
        let heard = self.heard.clone();
        if let Err(e) = thread::Builder::new().name(job.unit().into()).spawn(move || ran(&heard, job, units::run(job.unit()).map_err(|ended| said_why(job, ended)))) {
            ran(&self.heard, job, Err(format!("cannot start a thread for {}: {e}", job.unit())));
        }
    }

    /// The graphics driver is a module, so the light can come after the guard.
    fn backlight(&mut self) -> Result<Option<&Backlight>, String> {
        if self.backlight.is_none() {
            self.backlight = Backlight::find(Path::new(backlight::DIRECTORY)).map_err(|e| e.to_string())?;
        }
        Ok(self.backlight.as_ref())
    }

    fn say(&self, words: &Say) {
        let mut home = self.home.lock().expect("no thread panics with it");
        // It is gone, or going. The next one asks again.
        if home.as_ref().is_some_and(|home| say(home, words).is_err()) {
            *home = None;
        }
    }
}

fn ran(heard: &Sender<Heard>, job: Job, done: Result<(), String>) {
    match &done {
        Ok(()) => log::info!("{} is done", job.unit()),
        Err(why) => log::error!("{why}"),
    }
    heard.send(Heard::Ran(job, done)).expect("the guard listens as long as it runs");
}

/// What a failed job wrote about why, in place of systemd's "failed". Without it, systemd's
/// word with why that is missing.
fn said_why(job: Job, ended: String) -> String {
    let Some(path) = job.why() else { return ended };
    match fs::read_to_string(path) {
        Ok(why) if !why.trim().is_empty() => why.trim().to_owned(),
        Ok(_) => format!("{ended}, and {path} is empty"),
        Err(e) => format!("{ended}, and {path} can't be read: {e}"),
    }
}

fn gone(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}
