//! What the guard does about what it hears. Nothing here touches the device or looks at the
//! clock; main.rs does both.

use std::time::{Duration, Instant};

use sunday_guard::battery::{Charge, EMPTY, Reading};
use sunday_guard::{Ask, LOCK_CHOICES, PAIRS_WITHIN, SLEEP_CHOICES, Say, Turn};

/// With nobody signed in, the screen goes dark when nobody has used it for this long. Who is
/// signed in chooses when the device locks (`Watch::locks_after`).
pub const DARK_ALONE: Duration = Duration::from_secs(10 * 60);
/// The lock screen goes dark when nobody does anything on it.
pub const DARK_AFTER: Duration = Duration::from_secs(60);
/// How long sleep waits for Home to cover the screen. logind gives 5 seconds in all.
pub const COVERS_WITHIN: Duration = Duration::from_secs(2);
/// The press that wakes the device can arrive after it is awake. It asks for nothing more.
const WAKING: Duration = Duration::from_secs(2);
/// How long an empty battery's device stays on after it has said so.
pub const ENDS_AFTER: Duration = Duration::from_secs(60);
/// Switching off takes a moment, in which the battery is as empty as before.
const ENDING: Duration = Duration::from_secs(60);
/// While a job keeps the device from sleeping by itself, it looks again after this long.
const BUSY_AGAIN: Duration = Duration::from_secs(60);

/// What the guard has systemd run for Home, and waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// Asks for a powerwash at the next start (`systemd-factory-reset request`).
    Powerwash,
    /// `sunday-report`, which writes onto the SUNDAY partition.
    Report,
    /// The same, into Home's own directory.
    Collect,
    /// `sunday-install`, which puts Sunday onto the internal disk.
    Install,
    /// systemd's updater, which a timer starts once a day too. It goes on by itself: this job is
    /// done once it runs.
    Update,
}

impl Job {
    /// While any of these runs, the device doesn't sleep by itself (D56).
    pub const ALL: [Job; 5] = [Job::Powerwash, Job::Report, Job::Collect, Job::Install, Job::Update];

    pub fn unit(self) -> &'static str {
        match self {
            Job::Powerwash => "systemd-factory-reset-request.service",
            Job::Report => "sunday-report.service",
            Job::Collect => "sunday-report-collect.service",
            Job::Install => "sunday-install.service",
            Job::Update => "systemd-sysupdate-update.service",
        }
    }

    /// Where it writes why it failed, when it did, which says more than systemd's "failed".
    pub fn why(self) -> Option<&'static str> {
        match self {
            Job::Install => Some("/run/sunday-install/why"),
            Job::Powerwash | Job::Report | Job::Collect | Job::Update => None,
        }
    }
}

const REQUEST_POWERWASH: &str = "request a powerwash";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    Home(Ask),
    /// A Home has connected. It knows nothing yet.
    Came,
    PowerButton,
    /// The keys that lock.
    LockKeys,
    /// A key for brightness.
    Brighter(bool),
    /// Somebody used the keyboard or the touchpad.
    Used,
    /// The device is about to sleep, and waits for `Act::LetSleep`; or is awake again.
    Sleeping(bool),
    Volume(Turn),
    /// From time to time, also when nothing has changed.
    Battery(Reading),
    /// The last `Act::Lock` didn't work. The consoles can be switched.
    NotLocked,
    /// systemd is done with a job, and it worked or not.
    Ran(Job, Result<(), String>),
    /// The answer to `Act::Check`, after a fresh `Battery`: the unit of a job that runs now, if
    /// any does, or why that can't be known.
    Checked(Result<Option<&'static str>, String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    Say(Say),
    /// Remember, also after a restart, whether there is somebody to lock for.
    Owned(bool),
    /// Remember, also after a restart, after how many seconds without use it locks.
    LockAfter(u32),
    /// The same for how soon it sleeps by itself.
    SleepAfter(Option<u32>),
    /// It is time to sleep by itself: look at the battery and at what runs first.
    Check,
    /// `Sleep` that nobody asked for.
    SleepByItself,
    /// Put Home on the screen, and keep it there.
    Lock,
    Unlock,
    ShowHome,
    Light(bool),
    Brighter(bool),
    Sleep,
    /// What sleep waits for is done.
    LetSleep,
    /// Be asked before the next sleep.
    HoldSleep,
    Restart,
    PowerOff,
    /// Say everywhere that the device switches off after this time, or that it doesn't.
    Announce(Option<Duration>),
    /// Have systemd run it. How it ended is heard (`Heard::Ran`).
    Run(Job),
}

pub struct Watch {
    owned: bool,
    locked: bool,
    /// Home shows the lock screen, as far as it has said.
    covered: bool,
    /// Sleep waits until then at the latest.
    sleeps_by: Option<Instant>,
    used: Instant,
    woke: Option<Instant>,
    dark: bool,
    /// The battery is empty, and the device is switched off then.
    ends: Option<Instant>,
    /// It was told to switch off, at this time.
    ended: Option<Instant>,
    /// Nobody has used the device for this long: it locks itself.
    locks_after: Duration,
    /// Home shows a pairing code, and until then the device doesn't lock itself.
    pairs_until: Option<Instant>,
    /// The report being written. Asking for it again waits for it.
    reporting: Option<Job>,
    /// Sunday is being installed. Asking again waits for it.
    installing: bool,
    /// Nobody has used the device for this long: it sleeps, if it may. `None` is never.
    sleeps_after: Option<Duration>,
    /// The last use, or when it was unplugged, whichever is later. Waking is use. Unlike
    /// `used`, a lock that nobody asked for doesn't move it.
    quiet_since: Instant,
    /// The battery was discharging when it last said.
    on_battery: bool,
    /// Between logind's word that it is about to sleep and that it is awake.
    sleeping: bool,
    /// Not before then does it sleep by itself: it has just looked, or tried.
    sleeps_not_before: Option<Instant>,
}

impl Watch {
    /// `locks_after`: seconds, one of `LOCK_CHOICES`. `sleeps_after`: one of `SLEEP_CHOICES`.
    pub fn new(owned: bool, locked: bool, locks_after: u32, sleeps_after: Option<u32>, now: Instant) -> Watch {
        assert!(LOCK_CHOICES.contains(&locks_after), "{locks_after} seconds isn't one of the times to lock after");
        assert!(SLEEP_CHOICES.contains(&sleeps_after), "{sleeps_after:?} seconds isn't one of the times to sleep after");
        Watch {
            owned,
            locked,
            covered: false,
            sleeps_by: None,
            used: now,
            woke: None,
            dark: false,
            ends: None,
            ended: None,
            locks_after: Duration::from_secs(locks_after.into()),
            pairs_until: None,
            reporting: None,
            installing: false,
            sleeps_after: sleeps_after.map(|seconds| Duration::from_secs(seconds.into())),
            quiet_since: now,
            on_battery: false,
            sleeping: false,
            sleeps_not_before: None,
        }
    }

    pub fn hear(&mut self, heard: Heard, now: Instant) -> Vec<Act> {
        match heard {
            Heard::Came => {
                // A new Home shows no code, or says that it does.
                (self.covered, self.pairs_until) = (false, None);
                let sleeps = Say::SleepsAfter(self.sleeps_after.map(seconds));
                vec![Act::Say(Say::Locked(self.locked)), Act::Say(Say::LocksAfter(seconds(self.locks_after))), Act::Say(sleeps)]
            }
            Heard::Home(ask) => self.asked(ask, now),
            Heard::PowerButton => {
                let waking = self.woke.is_some_and(|woke| now.duration_since(woke) < WAKING);
                let was_dark = self.dark;
                let mut acts = self.use_it(now);
                // Like any key, on a dark screen it only brings back the light.
                if !waking && !was_dark {
                    acts.extend([Act::ShowHome, Act::Say(Say::PowerButton)]);
                }
                acts
            }
            Heard::LockKeys => {
                let mut acts = self.use_it(now);
                acts.extend(self.lock(now));
                acts
            }
            // Home has the sounds, and shows the volume.
            Heard::Volume(turn) => {
                let mut acts = self.use_it(now);
                acts.push(Act::Say(Say::Volume(turn)));
                acts
            }
            Heard::Brighter(up) => {
                let mut acts = self.use_it(now);
                acts.push(Act::Brighter(up));
                acts
            }
            Heard::Used => self.use_it(now),
            Heard::Sleeping(true) => {
                self.sleeping = true;
                let mut acts = self.lock(now);
                if self.locked && !self.covered {
                    self.sleeps_by = Some(now + COVERS_WITHIN);
                } else {
                    acts.push(Act::LetSleep);
                }
                acts
            }
            Heard::Sleeping(false) => {
                (self.sleeps_by, self.woke, self.sleeping) = (None, Some(now), false);
                let mut acts = self.use_it(now);
                acts.extend([Act::HoldSleep, Act::Say(Say::Awake)]);
                acts
            }
            Heard::Battery(reading) => self.battery(reading, now),
            Heard::NotLocked => {
                self.locked = false;
                let mut acts = vec![Act::Say(Say::Locked(false))];
                // It sleeps anyway: a device that stays on in a bag is worse.
                acts.extend(self.sleeps_by.take().map(|_| Act::LetSleep));
                acts
            }
            // The request is kept, so the restart asks at the keyboard.
            Heard::Ran(Job::Powerwash, Ok(())) => vec![Act::Restart],
            Heard::Ran(Job::Powerwash, Err(why)) => vec![Act::Say(Say::Failed { what: REQUEST_POWERWASH.to_owned(), why })],
            Heard::Ran(job @ (Job::Report | Job::Collect), done) => {
                self.reporting = None;
                vec![Act::Say(match done {
                    Ok(()) if job == Job::Collect => Say::ReportCollected,
                    Ok(()) => Say::ReportSaved,
                    Err(why) => Say::ReportFailed(why),
                })]
            }
            Heard::Ran(Job::Install, done) => {
                self.installing = false;
                vec![Act::Say(match done {
                    Ok(()) => Say::Installed,
                    Err(why) => Say::InstallFailed(why),
                })]
            }
            Heard::Ran(Job::Update, Ok(())) => Vec::new(),
            Heard::Ran(Job::Update, Err(why)) => vec![Act::Say(Say::UpdateFailed(why))],
            Heard::Checked(found) => self.checked(found, now),
        }
    }

    /// Time may have passed, and somebody may have come, since it was time.
    fn checked(&mut self, found: Result<Option<&'static str>, String>, now: Instant) -> Vec<Act> {
        let again = self.sleeps_after.map(|after| now + after);
        match found {
            Err(why) => {
                log::error!("not sleeping: {why}");
                self.sleeps_not_before = again;
                Vec::new()
            }
            Ok(Some(unit)) => {
                log::info!("not sleeping while {unit} runs");
                Vec::new()
            }
            Ok(None) if self.sleep_due().is_some_and(|due| now >= due) => {
                // Should it fail, the whole time passes before the next try.
                self.sleeps_not_before = again;
                vec![Act::SleepByItself]
            }
            Ok(None) => Vec::new(),
        }
    }

    fn asked(&mut self, ask: Ask, now: Instant) -> Vec<Act> {
        match ask {
            Ask::Owned(owned) if owned == self.owned => Vec::new(),
            Ask::Owned(owned) => {
                // Signing in or out takes a key or the screen: somebody is there.
                (self.owned, self.quiet_since) = (owned, now);
                let mut acts = vec![Act::Owned(owned)];
                if !owned {
                    // Nobody could unlock it any more.
                    acts.extend(self.unlock(now));
                }
                acts
            }
            Ask::Lock => self.lock(now),
            Ask::Unlock => self.unlock(now),
            Ask::Covered => {
                self.covered = self.locked;
                self.sleeps_by.take().map(|_| Act::LetSleep).into_iter().collect()
            }
            Ask::Sleep => vec![Act::Sleep],
            Ask::Restart => vec![Act::Restart],
            Ask::PowerOff => vec![Act::PowerOff],
            Ask::LockAfter(seconds) if LOCK_CHOICES.contains(&seconds) => {
                self.locks_after = Duration::from_secs(seconds.into());
                vec![Act::LockAfter(seconds), Act::Say(Say::LocksAfter(seconds))]
            }
            Ask::LockAfter(seconds) => vec![Act::Say(Say::Failed { what: "lock after that time".to_owned(), why: format!("{seconds} seconds isn't one of the choices") })],
            Ask::SleepAfter(after) if SLEEP_CHOICES.contains(&after) => {
                self.sleeps_after = after.map(|seconds| Duration::from_secs(seconds.into()));
                vec![Act::SleepAfter(after), Act::Say(Say::SleepsAfter(after))]
            }
            Ask::SleepAfter(after) => vec![Act::Say(Say::Failed { what: "sleep after that time".to_owned(), why: format!("{after:?} seconds isn't one of the choices") })],
            Ask::Pairing(shows) => {
                self.pairs_until = shows.then(|| now + PAIRS_WITHIN);
                Vec::new()
            }
            // Only whoever has the device open, on Home's own screen, can ask for these.
            Ask::Powerwash | Ask::SaveReport | Ask::CollectReport | Ask::Install | Ask::Update if !self.owned || self.locked => {
                let why = if self.locked { "the device is locked" } else { "nobody is signed in" }.to_owned();
                vec![Act::Say(match ask {
                    Ask::Powerwash => Say::Failed { what: REQUEST_POWERWASH.to_owned(), why },
                    Ask::Install => Say::InstallFailed(why),
                    Ask::Update => Say::UpdateFailed(why),
                    _ => Say::ReportFailed(why),
                })]
            }
            Ask::Powerwash => vec![Act::Run(Job::Powerwash)],
            Ask::SaveReport => self.report(Job::Report),
            Ask::CollectReport => self.report(Job::Collect),
            Ask::Install if self.installing => Vec::new(),
            Ask::Install => {
                self.installing = true;
                vec![Act::Run(Job::Install)]
            }
            // While it runs, systemd leaves it at that.
            Ask::Update => vec![Act::Run(Job::Update)],
        }
    }

    /// One at a time: both read everything there is.
    fn report(&mut self, job: Job) -> Vec<Act> {
        match self.reporting {
            Some(running) if running == job => Vec::new(),
            Some(_) => vec![Act::Say(Say::ReportFailed("another report is being written".to_owned()))],
            None => {
                self.reporting = Some(job);
                vec![Act::Run(job)]
            }
        }
    }

    /// An empty battery would stop the device in the middle of what it writes.
    fn battery(&mut self, reading: Reading, now: Instant) -> Vec<Act> {
        let empties = reading.charge == Charge::Discharging;
        // Unknown says nothing either way.
        if reading.charge != Charge::Unknown && std::mem::replace(&mut self.on_battery, empties) != empties && empties {
            self.quiet_since = now;
        }
        if empties && reading.percent <= EMPTY && self.ends.is_none() && self.ended.is_none_or(|at| now >= at + ENDING) {
            self.ends = Some(now + ENDS_AFTER);
            // So that it can be seen.
            let mut acts = self.use_it(now);
            acts.push(Act::Announce(Some(ENDS_AFTER)));
            acts
        } else if !empties && reading.charge != Charge::Unknown && self.ends.take().is_some() {
            vec![Act::Announce(None)]
        } else {
            Vec::new()
        }
    }

    fn lock(&mut self, now: Instant) -> Vec<Act> {
        if self.locked || !self.owned {
            return Vec::new();
        }
        (self.locked, self.covered) = (true, false);
        // It shows for a while before it goes dark, also after nobody was there for long.
        self.used = now;
        vec![Act::Lock, Act::Say(Say::Locked(true))]
    }

    fn unlock(&mut self, now: Instant) -> Vec<Act> {
        if !std::mem::take(&mut self.locked) {
            return Vec::new();
        }
        // A touch of the key is no input that the guard reads.
        (self.used, self.quiet_since) = (now, now);
        vec![Act::Unlock, Act::Say(Say::Locked(false))]
    }

    fn use_it(&mut self, now: Instant) -> Vec<Act> {
        (self.used, self.quiet_since) = (now, now);
        if std::mem::take(&mut self.dark) { vec![Act::Light(true)] } else { Vec::new() }
    }

    /// When an open device locks itself, if nobody uses it before.
    fn locks_at(&self) -> Instant {
        let quiet = self.used + self.locks_after;
        self.pairs_until.map_or(quiet, |until| quiet.max(until))
    }

    /// When it is time to sleep by itself, if nobody uses it before and nothing else changes:
    /// only on battery, and only locked or with nobody signed in.
    fn sleep_due(&self) -> Option<Instant> {
        if self.sleeping || !self.on_battery || (self.owned && !self.locked) {
            return None;
        }
        let quiet = self.quiet_since + self.sleeps_after?;
        Some(self.pairs_until.map_or(quiet, |until| quiet.max(until)))
    }

    /// The same, but not at once again after it has looked.
    fn sleeps_at(&self) -> Option<Instant> {
        let due = self.sleep_due()?;
        Some(self.sleeps_not_before.map_or(due, |not_before| due.max(not_before)))
    }

    /// When `tick` has something to do, if nothing is heard before.
    pub fn next(&self) -> Option<Instant> {
        let quiet = match (self.locked, self.owned) {
            (true, _) => (!self.dark).then(|| self.used + DARK_AFTER),
            (false, true) => Some(self.locks_at()),
            (false, false) => (!self.dark).then(|| self.used + DARK_ALONE),
        };
        quiet.into_iter().chain(self.sleeps_by).chain(self.ends).chain(self.sleeps_at()).min()
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Act> {
        let mut acts = Vec::new();
        if self.sleeps_by.is_some_and(|by| now >= by) {
            self.sleeps_by = None;
            log::warn!("Home didn't cover the screen in time; sleeping with the consoles locked");
            acts.push(Act::LetSleep);
        }
        if self.ends.is_some_and(|at| now >= at) {
            (self.ends, self.ended) = (None, Some(now));
            acts.push(Act::PowerOff);
        }
        let quiet = now.duration_since(self.used);
        // An open device stays lit until it locks.
        let goes_dark = match (self.locked, self.owned) {
            (true, _) => quiet >= DARK_AFTER,
            (false, true) => false,
            (false, false) => quiet >= DARK_ALONE,
        };
        if !self.locked && self.owned && now >= self.locks_at() {
            acts.extend(self.lock(now));
        } else if !self.dark && goes_dark {
            self.dark = true;
            acts.push(Act::Light(false));
        }
        // After the lock: it may be locked only now.
        if self.sleeps_at().is_some_and(|at| now >= at) {
            self.sleeps_not_before = Some(now + BUSY_AGAIN);
            acts.push(Act::Check);
        }
        acts
    }
}

fn seconds(time: Duration) -> u32 {
    u32::try_from(time.as_secs()).expect("one of the choices")
}

#[cfg(test)]
mod tests {
    use super::*;
    use sunday_guard::SLEEPS_FIRST;

    const LOCKED: [Act; 2] = [Act::Lock, Act::Say(Say::Locked(true))];
    const UNLOCKED: [Act; 2] = [Act::Unlock, Act::Say(Say::Locked(false))];

    fn after(now: Instant, seconds: u64) -> Instant {
        now + Duration::from_secs(seconds)
    }

    #[test]
    fn locks_when_asked_and_only_for_somebody() {
        let now = Instant::now();
        let mut watch = Watch::new(false, false, 900, SLEEPS_FIRST, now);
        assert_eq!(watch.hear(Heard::Home(Ask::Lock), now), []);
        assert_eq!(watch.hear(Heard::Home(Ask::Owned(true)), now), [Act::Owned(true)]);
        assert_eq!(watch.hear(Heard::Home(Ask::Owned(true)), now), []);
        assert_eq!(watch.hear(Heard::Home(Ask::Lock), now), LOCKED);
        assert_eq!(watch.hear(Heard::Home(Ask::Lock), now), []);
        // Another Home, after the first one ended.
        assert_eq!(watch.hear(Heard::Came, now), [Act::Say(Say::Locked(true)), Act::Say(Say::LocksAfter(900)), Act::Say(Say::SleepsAfter(Some(600)))]);
        assert_eq!(watch.hear(Heard::Home(Ask::Unlock), now), UNLOCKED);
        assert_eq!(watch.hear(Heard::Home(Ask::Unlock), now), []);
    }

    #[test]
    fn nobody_left_means_nothing_to_lock() {
        let now = Instant::now();
        let mut watch = Watch::new(true, true, 900, SLEEPS_FIRST, now);
        let acts = watch.hear(Heard::Home(Ask::Owned(false)), now);
        assert_eq!(acts, [&[Act::Owned(false)][..], &UNLOCKED].concat());
    }

    #[test]
    fn locks_itself_and_then_goes_dark() {
        let start = Instant::now();
        let mut watch = Watch::new(true, false, 900, SLEEPS_FIRST, start);
        assert_eq!(watch.hear(Heard::Used, after(start, 5)), []);
        assert_eq!(watch.next(), Some(after(start, 905)));
        assert_eq!(watch.tick(after(start, 904)), []);
        let locked = after(start, 905);
        assert_eq!(watch.tick(locked), LOCKED);
        assert_eq!(watch.next(), Some(after(locked, 60)), "the lock screen can be seen first");
        assert_eq!(watch.tick(after(locked, 60)), [Act::Light(false)]);
        assert_eq!(watch.next(), None, "there is nothing left to wait for");
        assert_eq!(watch.hear(Heard::Used, after(locked, 90)), [Act::Light(true)]);
        assert_eq!(watch.hear(Heard::Used, after(locked, 91)), []);
        assert_eq!(watch.next(), Some(after(locked, 151)));
    }

    #[test]
    fn locks_after_what_was_chosen() {
        let start = Instant::now();
        let mut watch = Watch::new(true, false, 15, SLEEPS_FIRST, start);
        assert_eq!(watch.next(), Some(after(start, 15)));
        assert_eq!(watch.hear(Heard::Home(Ask::LockAfter(30)), start), [Act::LockAfter(30), Act::Say(Say::LocksAfter(30))]);
        assert_eq!(watch.next(), Some(after(start, 30)));
        let refused = watch.hear(Heard::Home(Ask::LockAfter(10)), start);
        assert!(matches!(refused.as_slice(), [Act::Say(Say::Failed { .. })]), "{refused:?}");
        assert_eq!(watch.next(), Some(after(start, 30)), "as it was");
        // Before it locks, a long choice doesn't make it go dark.
        let mut long = Watch::new(true, false, 30 * 60, SLEEPS_FIRST, start);
        assert_eq!(long.tick(after(start, 20 * 60)), []);
        assert_eq!(long.tick(after(start, 30 * 60)), LOCKED);
    }

    #[test]
    fn a_pairing_code_keeps_it_open() {
        let start = Instant::now();
        let mut watch = Watch::new(true, false, 15, SLEEPS_FIRST, start);
        assert_eq!(watch.hear(Heard::Home(Ask::Pairing(true)), after(start, 10)), []);
        assert_eq!(watch.next(), Some(after(start, 310)));
        assert_eq!(watch.tick(after(start, 309)), []);
        assert_eq!(watch.tick(after(start, 310)), LOCKED, "nobody came back");

        // Used at the end of it, it stays open as long as always.
        let mut watch = Watch::new(true, false, 15, SLEEPS_FIRST, start);
        watch.hear(Heard::Home(Ask::Pairing(true)), start);
        watch.hear(Heard::Used, after(start, 299));
        assert_eq!(watch.next(), Some(after(start, 314)));

        // Paired, it locks as before, and so it does with a Home that has just started.
        for over in [Heard::Home(Ask::Pairing(false)), Heard::Came] {
            let mut watch = Watch::new(true, false, 15, SLEEPS_FIRST, start);
            watch.hear(Heard::Home(Ask::Pairing(true)), start);
            watch.hear(over, after(start, 5));
            assert_eq!(watch.next(), Some(after(start, 15)));
        }
    }

    #[test]
    fn a_pairing_code_doesnt_stop_who_locks_it() {
        let start = Instant::now();
        let mut watch = Watch::new(true, false, 15, SLEEPS_FIRST, start);
        watch.hear(Heard::Home(Ask::Pairing(true)), start);
        assert_eq!(watch.hear(Heard::LockKeys, after(start, 20)), LOCKED);
        assert_eq!(watch.next(), Some(after(start, 80)), "and it goes dark");
    }

    #[test]
    fn a_powerwash_is_asked_for_then_it_restarts() {
        let now = Instant::now();
        let mut watch = Watch::new(true, false, 900, SLEEPS_FIRST, now);
        assert_eq!(watch.hear(Heard::Home(Ask::Powerwash), now), [Act::Run(Job::Powerwash)]);
        assert_eq!(watch.hear(Heard::Ran(Job::Powerwash, Ok(())), now), [Act::Restart]);
        let failed = watch.hear(Heard::Ran(Job::Powerwash, Err("no EFI".into())), now);
        assert_eq!(failed, [Act::Say(Say::Failed { what: "request a powerwash".into(), why: "no EFI".into() })], "and it doesn't restart");
    }

    #[test]
    fn sunday_is_installed_once_at_a_time() {
        let now = Instant::now();
        let mut watch = Watch::new(true, false, 900, SLEEPS_FIRST, now);
        assert_eq!(watch.hear(Heard::Home(Ask::Install), now), [Act::Run(Job::Install)]);
        assert_eq!(watch.hear(Heard::Home(Ask::Install), now), [], "the first one answers");
        assert_eq!(watch.hear(Heard::Ran(Job::Install, Ok(())), now), [Act::Say(Say::Installed)]);
        assert_eq!(watch.hear(Heard::Home(Ask::Install), now), [Act::Run(Job::Install)]);
        let failed = watch.hear(Heard::Ran(Job::Install, Err("no NVMe disk".into())), now);
        assert_eq!(failed, [Act::Say(Say::InstallFailed("no NVMe disk".into()))]);
    }

    #[test]
    fn the_updater_is_only_started() {
        let now = Instant::now();
        let mut watch = Watch::new(true, false, 900, SLEEPS_FIRST, now);
        assert_eq!(watch.hear(Heard::Home(Ask::Update), now), [Act::Run(Job::Update)]);
        assert_eq!(watch.hear(Heard::Ran(Job::Update, Ok(())), now), [], "how it goes is seen elsewhere");
        let failed = watch.hear(Heard::Ran(Job::Update, Err("no unit".into())), now);
        assert_eq!(failed, [Act::Say(Say::UpdateFailed("no unit".into()))]);
    }

    #[test]
    fn a_report_is_written_once_at_a_time() {
        let now = Instant::now();
        let mut watch = Watch::new(true, false, 900, SLEEPS_FIRST, now);
        assert_eq!(watch.hear(Heard::Home(Ask::SaveReport), now), [Act::Run(Job::Report)]);
        assert_eq!(watch.hear(Heard::Home(Ask::SaveReport), now), [], "the first one answers");
        assert_eq!(watch.hear(Heard::Ran(Job::Report, Ok(())), now), [Act::Say(Say::ReportSaved)]);
        assert_eq!(watch.hear(Heard::Home(Ask::SaveReport), now), [Act::Run(Job::Report)]);
        assert_eq!(watch.hear(Heard::Ran(Job::Report, Err("full".into())), now), [Act::Say(Say::ReportFailed("full".into()))]);
        assert_eq!(watch.hear(Heard::Home(Ask::CollectReport), now), [Act::Run(Job::Collect)]);
        assert_eq!(watch.hear(Heard::Home(Ask::CollectReport), now), []);
        assert_eq!(watch.hear(Heard::Home(Ask::SaveReport), now), [Act::Say(Say::ReportFailed("another report is being written".into()))]);
        assert_eq!(watch.hear(Heard::Ran(Job::Collect, Ok(())), now), [Act::Say(Say::ReportCollected)]);
        assert_eq!(watch.hear(Heard::Home(Ask::SaveReport), now), [Act::Run(Job::Report)]);
    }

    #[test]
    fn only_an_open_device_asks_for_them() {
        let now = Instant::now();
        let refused = |watch: &mut Watch, why: &str| {
            let powerwash = Act::Say(Say::Failed { what: "request a powerwash".into(), why: why.into() });
            assert_eq!(watch.hear(Heard::Home(Ask::Powerwash), now), [powerwash]);
            assert_eq!(watch.hear(Heard::Home(Ask::SaveReport), now), [Act::Say(Say::ReportFailed(why.into()))]);
            assert_eq!(watch.hear(Heard::Home(Ask::CollectReport), now), [Act::Say(Say::ReportFailed(why.into()))]);
            assert_eq!(watch.hear(Heard::Home(Ask::Install), now), [Act::Say(Say::InstallFailed(why.into()))]);
            assert_eq!(watch.hear(Heard::Home(Ask::Update), now), [Act::Say(Say::UpdateFailed(why.into()))]);
        };
        refused(&mut Watch::new(true, true, 900, SLEEPS_FIRST, now), "the device is locked");
        refused(&mut Watch::new(false, false, 900, SLEEPS_FIRST, now), "nobody is signed in");
    }

    #[test]
    #[should_panic(expected = "isn't one of the times")]
    fn takes_only_the_choices() {
        Watch::new(true, false, 10, SLEEPS_FIRST, Instant::now());
    }

    #[test]
    fn with_nobody_signed_in_it_only_goes_dark() {
        let start = Instant::now();
        let mut watch = Watch::new(false, false, 900, SLEEPS_FIRST, start);
        assert_eq!(watch.tick(after(start, 600)), [Act::Light(false)]);
        assert_eq!(watch.next(), None);
        assert_eq!(watch.hear(Heard::Home(Ask::Owned(true)), after(start, 700)), [Act::Owned(true)]);
        assert!(watch.next().is_some());
    }

    #[test]
    fn sleep_waits_until_the_screen_is_covered() {
        let now = Instant::now();
        let mut watch = Watch::new(true, false, 900, SLEEPS_FIRST, now);
        assert_eq!(watch.hear(Heard::Home(Ask::Sleep), now), [Act::Sleep]);
        assert_eq!(watch.hear(Heard::Sleeping(true), now), LOCKED);
        assert_eq!(watch.hear(Heard::Home(Ask::Covered), now), [Act::LetSleep]);
        assert_eq!(watch.hear(Heard::Home(Ask::Covered), now), []);
        assert_eq!(watch.hear(Heard::Sleeping(false), after(now, 3600)), [Act::HoldSleep, Act::Say(Say::Awake)]);

        // It is locked and covered already.
        assert_eq!(watch.hear(Heard::Sleeping(true), after(now, 3700)), [Act::LetSleep]);
    }

    #[test]
    fn sleep_does_not_wait_for_ever() {
        let now = Instant::now();
        let mut watch = Watch::new(true, false, 900, SLEEPS_FIRST, now);
        watch.hear(Heard::Sleeping(true), now);
        assert_eq!(watch.next(), Some(now + COVERS_WITHIN));
        assert_eq!(watch.tick(now + COVERS_WITHIN), [Act::LetSleep]);

        let mut nobody = Watch::new(false, false, 900, SLEEPS_FIRST, now);
        assert_eq!(nobody.hear(Heard::Sleeping(true), now), [Act::LetSleep]);

        let mut failing = Watch::new(true, false, 900, SLEEPS_FIRST, now);
        failing.hear(Heard::Sleeping(true), now);
        assert_eq!(failing.hear(Heard::NotLocked, now), [Act::Say(Say::Locked(false)), Act::LetSleep]);
    }

    #[test]
    fn the_power_button_asks_unless_it_wakes() {
        let now = Instant::now();
        let mut watch = Watch::new(true, false, 900, SLEEPS_FIRST, now);
        let asks = [Act::ShowHome, Act::Say(Say::PowerButton)];
        assert_eq!(watch.hear(Heard::PowerButton, now), asks);
        watch.hear(Heard::Sleeping(true), now);
        watch.hear(Heard::Home(Ask::Covered), now);
        watch.hear(Heard::Sleeping(false), after(now, 100));
        assert_eq!(watch.hear(Heard::PowerButton, after(now, 101)), [], "it was what woke it");
        assert_eq!(watch.hear(Heard::PowerButton, after(now, 110)), asks);
        assert_eq!(watch.tick(after(now, 170)), [Act::Light(false)]);
        assert_eq!(watch.hear(Heard::PowerButton, after(now, 180)), [Act::Light(true)]);
    }

    #[test]
    fn an_empty_battery_switches_it_off() {
        let now = Instant::now();
        let at = |percent, charge| Heard::Battery(Reading { percent, charge });
        let mut watch = Watch::new(false, false, 900, SLEEPS_FIRST, now);
        assert_eq!(watch.hear(at(4, Charge::Discharging), now), []);
        assert_eq!(watch.hear(at(3, Charge::Charging), now), []);
        assert_eq!(watch.hear(at(3, Charge::Discharging), now), [Act::Announce(Some(ENDS_AFTER))]);
        assert_eq!(watch.hear(at(3, Charge::Discharging), after(now, 5)), [], "it doesn't start again");
        assert_eq!(watch.hear(at(4, Charge::Discharging), after(now, 6)), [], "only the charger calls it off");
        assert_eq!(watch.hear(at(3, Charge::Unknown), after(now, 7)), []);
        assert_eq!(watch.hear(at(3, Charge::Charging), after(now, 10)), [Act::Announce(None)]);
        assert_eq!(watch.tick(after(now, 61)), []);

        let start = after(now, 100);
        watch.hear(at(2, Charge::Discharging), start);
        assert_eq!(watch.next(), Some(after(start, 60)));
        assert_eq!(watch.tick(after(start, 60)), [Act::PowerOff]);
        assert_eq!(watch.hear(at(2, Charge::Discharging), after(start, 65)), [], "it is switching off");
        assert_eq!(watch.hear(at(2, Charge::Discharging), after(start, 125)), [Act::Announce(Some(ENDS_AFTER))], "or not, and then it tries again");
    }

    #[test]
    fn a_dark_screen_lights_up_for_the_empty_battery() {
        let now = Instant::now();
        let mut watch = Watch::new(true, true, 900, SLEEPS_FIRST, now);
        watch.tick(after(now, 60));
        let empty = Heard::Battery(Reading { percent: 3, charge: Charge::Discharging });
        assert_eq!(watch.hear(empty, after(now, 70)), [Act::Light(true), Act::Announce(Some(ENDS_AFTER))]);
    }

    #[test]
    fn keys_lock_it() {
        let now = Instant::now();
        assert_eq!(Watch::new(true, false, 900, SLEEPS_FIRST, now).hear(Heard::LockKeys, now), LOCKED);
        assert_eq!(Watch::new(false, false, 900, SLEEPS_FIRST, now).hear(Heard::LockKeys, now), []);
    }

    #[test]
    fn the_volume_is_homes() {
        let now = Instant::now();
        let mut watch = Watch::new(true, true, 900, SLEEPS_FIRST, now);
        watch.tick(after(now, 60));
        assert_eq!(watch.hear(Heard::Volume(Turn::Up), after(now, 61)), [Act::Light(true), Act::Say(Say::Volume(Turn::Up))]);
        assert_eq!(watch.hear(Heard::Volume(Turn::Off), after(now, 62)), [Act::Say(Say::Volume(Turn::Off))], "locked or not");
    }

    #[test]
    fn brightness_is_also_use() {
        let now = Instant::now();
        let mut watch = Watch::new(true, true, 900, SLEEPS_FIRST, now);
        watch.tick(after(now, 60));
        assert_eq!(watch.hear(Heard::Brighter(true), after(now, 70)), [Act::Light(true), Act::Brighter(true)]);
    }

    const DISCHARGING: Heard = Heard::Battery(Reading { percent: 80, charge: Charge::Discharging });
    const CHARGING: Heard = Heard::Battery(Reading { percent: 80, charge: Charge::Charging });
    const IDLE: Heard = Heard::Checked(Ok(None));

    /// Locked, on battery since `start`, sleeping after 10 minutes.
    fn locked_on_battery(start: Instant) -> Watch {
        let mut watch = Watch::new(true, true, 900, SLEEPS_FIRST, start);
        assert_eq!(watch.hear(DISCHARGING, start), []);
        watch
    }

    /// Everything up to then that is only about the screen.
    fn goes_dark(watch: &mut Watch, start: Instant) {
        assert_eq!(watch.tick(after(start, 60)), [Act::Light(false)]);
    }

    #[test]
    fn locked_and_on_battery_it_sleeps_by_itself() {
        let start = Instant::now();
        let mut watch = locked_on_battery(start);
        goes_dark(&mut watch, start);
        assert_eq!(watch.next(), Some(after(start, 600)));
        assert_eq!(watch.tick(after(start, 599)), []);
        assert_eq!(watch.tick(after(start, 600)), [Act::Check]);
        assert_eq!(watch.hear(IDLE, after(start, 600)), [Act::SleepByItself]);
    }

    #[test]
    fn so_does_one_that_nobody_is_signed_in_on() {
        let start = Instant::now();
        let mut watch = Watch::new(false, false, 900, Some(300), start);
        watch.hear(DISCHARGING, start);
        assert_eq!(watch.tick(after(start, 300)), [Act::Check]);
        assert_eq!(watch.hear(IDLE, after(start, 300)), [Act::SleepByItself]);
        assert_eq!(watch.hear(Heard::Sleeping(true), after(start, 300)), [Act::LetSleep]);
    }

    #[test]
    fn an_open_device_locks_first_and_counts_from_the_last_use() {
        let start = Instant::now();
        let mut watch = Watch::new(true, false, 15, SLEEPS_FIRST, start);
        watch.hear(DISCHARGING, start);
        assert_eq!(watch.tick(after(start, 15)), LOCKED);
        assert_eq!(watch.tick(after(start, 75)), [Act::Light(false)]);
        assert_eq!(watch.next(), Some(after(start, 600)), "locking was no use of it");

        // It locks later than it would sleep: then it sleeps as soon as it has locked.
        let mut late = Watch::new(true, false, 30 * 60, Some(300), start);
        late.hear(DISCHARGING, start);
        assert_eq!(late.tick(after(start, 300)), [], "open, it stays awake");
        assert_eq!(late.tick(after(start, 1800)), [&LOCKED[..], &[Act::Check]].concat());
        assert_eq!(late.hear(IDLE, after(start, 1800)), [Act::SleepByItself]);
        assert_eq!(late.hear(Heard::Sleeping(true), after(start, 1800)), [], "it waits for the lock screen");
        assert_eq!(late.hear(Heard::Home(Ask::Covered), after(start, 1800)), [Act::LetSleep]);
    }

    #[test]
    fn never_on_the_charger_or_without_a_battery() {
        let start = Instant::now();
        let mut none = Watch::new(false, false, 900, SLEEPS_FIRST, start);
        none.tick(after(start, 3600));
        assert_eq!(none.next(), None);
        for charge in [Charge::Charging, Charge::NotCharging, Charge::Full, Charge::Unknown] {
            let mut watch = Watch::new(false, false, 900, SLEEPS_FIRST, start);
            watch.hear(Heard::Battery(Reading { percent: 80, charge }), start);
            assert_eq!(watch.tick(after(start, 3600)), [Act::Light(false)], "{charge:?}");
            assert_eq!(watch.next(), None, "{charge:?}");
        }
        // Plugged in between the last reading and the look before sleeping.
        let mut watch = locked_on_battery(start);
        goes_dark(&mut watch, start);
        assert_eq!(watch.tick(after(start, 600)), [Act::Check]);
        assert_eq!(watch.hear(CHARGING, after(start, 600)), []);
        assert_eq!(watch.hear(IDLE, after(start, 600)), []);
        assert_eq!(watch.next(), None);
    }

    #[test]
    fn the_time_counts_from_unplugging_if_that_is_later() {
        let start = Instant::now();
        let mut watch = Watch::new(false, false, 900, SLEEPS_FIRST, start);
        watch.hear(CHARGING, start);
        watch.tick(after(start, 3600));
        watch.hear(DISCHARGING, after(start, 4000));
        assert_eq!(watch.next(), Some(after(start, 4600)));
        // Further readings, and one that says nothing, don't start it again.
        watch.hear(DISCHARGING, after(start, 4100));
        watch.hear(Heard::Battery(Reading { percent: 79, charge: Charge::Unknown }), after(start, 4200));
        assert_eq!(watch.next(), Some(after(start, 4600)));
        // Plugged in and out again, it does.
        watch.hear(CHARGING, after(start, 4300));
        watch.hear(DISCHARGING, after(start, 4400));
        assert_eq!(watch.next(), Some(after(start, 5000)));
        // And use after that moves it on.
        watch.hear(Heard::Used, after(start, 4500));
        assert_eq!(watch.tick(after(start, 5000)), []);
        assert_eq!(watch.tick(after(start, 5100)), [Act::Light(false), Act::Check]);
    }

    #[test]
    fn every_use_starts_the_time_again() {
        let start = Instant::now();
        for heard in [Heard::Used, Heard::PowerButton, Heard::LockKeys, Heard::Volume(Turn::Up), Heard::Brighter(true), Heard::Home(Ask::Owned(false))] {
            let mut watch = locked_on_battery(start);
            watch.hear(heard.clone(), after(start, 500));
            assert_eq!(watch.sleep_due(), Some(after(start, 1100)), "{heard:?}");
        }
        // A touch of the key unlocks, and it locks again.
        let mut watch = locked_on_battery(start);
        watch.hear(Heard::Home(Ask::Unlock), after(start, 500));
        assert_eq!(watch.sleep_due(), None, "open");
        watch.hear(Heard::Home(Ask::Lock), after(start, 900));
        assert_eq!(watch.sleep_due(), Some(after(start, 1100)), "locking is no use by itself");
    }

    #[test]
    fn a_job_keeps_it_awake() {
        let start = Instant::now();
        let mut watch = locked_on_battery(start);
        goes_dark(&mut watch, start);
        for job in Job::ALL {
            let at = watch.next().unwrap();
            assert_eq!(watch.tick(at), [Act::Check]);
            assert_eq!(watch.hear(Heard::Checked(Ok(Some(job.unit()))), at), [], "{job:?}");
            assert_eq!(watch.next(), Some(at + BUSY_AGAIN), "it looks again soon");
        }
        // Once it has ended, the time without use has long passed.
        let at = watch.next().unwrap();
        assert_eq!(watch.tick(at), [Act::Check]);
        assert_eq!(watch.hear(IDLE, at), [Act::SleepByItself]);
    }

    #[test]
    fn a_pairing_screen_keeps_it_awake() {
        let start = Instant::now();
        let mut watch = locked_on_battery(start);
        watch.hear(Heard::Home(Ask::Pairing(true)), after(start, 500));
        goes_dark(&mut watch, start);
        assert_eq!(watch.tick(after(start, 600)), []);
        assert_eq!(watch.next(), Some(after(start, 800)), "for 5 minutes at most");
        assert_eq!(watch.tick(after(start, 800)), [Act::Check]);

        let mut over = locked_on_battery(start);
        over.hear(Heard::Home(Ask::Pairing(true)), after(start, 500));
        over.hear(Heard::Home(Ask::Pairing(false)), after(start, 550));
        assert_eq!(over.sleep_due(), Some(after(start, 600)));
    }

    #[test]
    fn a_sleep_that_fails_is_tried_after_the_whole_time() {
        let start = Instant::now();
        let mut watch = locked_on_battery(start);
        goes_dark(&mut watch, start);
        watch.tick(after(start, 600));
        assert_eq!(watch.hear(IDLE, after(start, 600)), [Act::SleepByItself]);
        // logind refused, and nothing more is heard.
        assert_eq!(watch.next(), Some(after(start, 1200)));
        assert_eq!(watch.tick(after(start, 1199)), []);
        assert_eq!(watch.tick(after(start, 1200)), [Act::Check]);
        // The same when it can't be known whether something runs.
        assert_eq!(watch.hear(Heard::Checked(Err("no bus".into())), after(start, 1200)), []);
        assert_eq!(watch.next(), Some(after(start, 1800)));
    }

    #[test]
    fn waking_is_use() {
        let start = Instant::now();
        let mut watch = locked_on_battery(start);
        watch.hear(Heard::Sleeping(true), after(start, 599));
        watch.hear(Heard::Home(Ask::Covered), after(start, 599));
        // The clock stands still in a sleep, so the time can pass before it is heard that it
        // is awake. It doesn't go straight back to sleep.
        assert_eq!(watch.tick(after(start, 601)), [Act::Light(false)]);
        assert_eq!(watch.next(), None);
        watch.hear(Heard::Sleeping(false), after(start, 602));
        assert_eq!(watch.next(), Some(after(start, 662)), "the screen");
        watch.tick(after(start, 662));
        assert_eq!(watch.next(), Some(after(start, 1202)));
    }

    #[test]
    fn who_comes_while_it_looks_keeps_it_awake() {
        let start = Instant::now();
        let mut watch = locked_on_battery(start);
        watch.tick(after(start, 600));
        watch.hear(Heard::Used, after(start, 600));
        assert_eq!(watch.hear(IDLE, after(start, 600)), []);
        assert_eq!(watch.sleeps_at(), Some(after(start, 1200)));
    }

    #[test]
    fn sleeps_after_what_was_chosen() {
        let start = Instant::now();
        let mut watch = locked_on_battery(start);
        goes_dark(&mut watch, start);
        let chosen = |after| [Act::SleepAfter(after), Act::Say(Say::SleepsAfter(after))];
        assert_eq!(watch.hear(Heard::Home(Ask::SleepAfter(None)), after(start, 70)), chosen(None));
        assert_eq!((watch.next(), watch.tick(after(start, 9999))), (None, vec![]), "never");
        assert_eq!(watch.hear(Heard::Home(Ask::SleepAfter(Some(1800))), after(start, 70)), chosen(Some(1800)));
        assert_eq!(watch.next(), Some(after(start, 1800)));
        let refused = watch.hear(Heard::Home(Ask::SleepAfter(Some(60))), after(start, 70));
        assert!(matches!(refused.as_slice(), [Act::Say(Say::Failed { .. })]), "{refused:?}");
        assert_eq!(watch.next(), Some(after(start, 1800)), "as it was");
    }

    #[test]
    #[should_panic(expected = "isn't one of the times")]
    fn sleeps_only_after_the_choices() {
        Watch::new(true, false, 15, Some(60), Instant::now());
    }
}
