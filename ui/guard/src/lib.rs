//! What Home and the guard say to each other (docs/decisions.md D30). The guard is the program
//! of this crate: the only one of Sunday's that runs as root. It keeps the device locked, puts
//! it to sleep and switches it off.
//!
//! It listens on a socket that only Home's user can connect to. Each message is a line of JSON.

pub mod backlight;
pub mod battery;
pub mod units;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// How long nobody uses the device before it locks itself, in seconds: the choices Settings
/// offers (docs/decisions.md D36). The guard takes no other.
pub const LOCK_CHOICES: [u32; 6] = [5, 15, 30, 60, 15 * 60, 30 * 60];
/// The choice of a device on which nobody has made one.
pub const LOCKS_FIRST: u32 = 15;

/// How long a locked device on battery, or one that nobody is signed in on, goes unused before
/// it sleeps by itself, in seconds: the choices Settings offers (docs/decisions.md D56). `None`
/// is never. The guard takes no other.
pub const SLEEP_CHOICES: [Option<u32>; 4] = [Some(5 * 60), Some(10 * 60), Some(30 * 60), None];
/// The choice of a device on which nobody has made one.
pub const SLEEPS_FIRST: Option<u32> = Some(10 * 60);

/// While a code waits to be entered somewhere else, the device stays open this long at most.
/// Sunshine takes a code for as long (docs/decisions.md D42).
pub const PAIRS_WITHIN: Duration = Duration::from_secs(5 * 60);

/// Where it listens, below the directory for what runs: /run on the device.
pub fn socket(run: &Path) -> PathBuf {
    run.join("sunday-guard/home")
}

/// While the battery is so empty that the device is about to switch off, this file says when, in
/// milliseconds of the kernel's monotonic clock. Any program may show it.
fn end_file(run: &Path) -> PathBuf {
    run.join("sunday-guard/power-off-at")
}

fn uptime() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    Duration::new(now.tv_sec.unsigned_abs(), u32::try_from(now.tv_nsec).expect("less than a second"))
}

/// Says that the device switches off after this time, or that it doesn't.
pub fn announce_end(run: &Path, left: Option<Duration>) -> io::Result<()> {
    let file = end_file(run);
    match left {
        Some(left) => std::fs::write(file, (uptime() + left).as_millis().to_string()),
        None => match std::fs::remove_file(file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done,
        },
    }
}

/// How long it is until the device switches off, if it is about to.
pub fn end(run: &Path) -> io::Result<Option<Duration>> {
    match std::fs::read_to_string(end_file(run)) {
        // It is written in two steps.
        Ok(text) if text.is_empty() => Ok(None),
        Ok(text) => {
            let at = text.parse().map(Duration::from_millis).map_err(|e| io::Error::other(format!("{text:?}: {e}")))?;
            Ok(Some(at.saturating_sub(uptime())))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Which console is on the screen, such as tty1.
pub fn shown_console() -> io::Result<String> {
    std::fs::read_to_string("/sys/class/tty/tty0/active").map(|name| name.trim().to_owned())
}

/// What Home asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Whether anybody is signed in. Without, there is nothing to lock, and nobody who could
    /// unlock it.
    Owned(bool),
    Lock,
    /// The person has shown that it is them.
    Unlock,
    /// The lock screen is what can be seen now.
    Covered,
    Sleep,
    Restart,
    PowerOff,
    /// Lock after nobody has used the device for this many seconds, one of `LOCK_CHOICES`.
    LockAfter(u32),
    /// Sleep by itself after this many seconds without use, or never: one of `SLEEP_CHOICES`.
    SleepAfter(Option<u32>),
    /// Whether the screen shows something that a person has to enter or do somewhere else, such
    /// as a pairing code. The device then doesn't lock itself, for `PAIRS_WITHIN` at most.
    Pairing(bool),
    /// Ask for a powerwash at the next start, then restart. Nothing is erased unless somebody
    /// at the keyboard confirms it then (docs/decisions.md D15).
    Powerwash,
    /// Write a diagnostics report onto the SUNDAY partition (docs/decisions.md D19).
    SaveReport,
    /// Write one into Home's own directory, which Home then sends (docs/decisions.md D51).
    CollectReport,
    /// Put Sunday onto this computer's internal disk, erasing all of it (docs/decisions.md D39).
    Install,
    /// Look for a newer Sunday now, and download it, as happens once a day anyway (D50). How it
    /// goes is for all to see (ui/src/updates.rs).
    Update,
}

/// What the volume keys do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    Up,
    Down,
    /// Off, or on again.
    Off,
}

/// What the guard tells Home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Say {
    /// The first thing a Home hears, and again at each change.
    Locked(bool),
    /// How many seconds without use lock the device. Said with the first, and at each change.
    LocksAfter(u32),
    /// After how many seconds without use it sleeps by itself, or never. Said like `LocksAfter`.
    SleepsAfter(Option<u32>),
    /// The power button was pressed, and Home is on the screen.
    PowerButton,
    /// A volume key was pressed, or is held.
    Volume(Turn),
    /// The device has slept, and is awake again.
    Awake,
    /// Something that was asked for can't be done.
    Failed { what: String, why: String },
    /// The diagnostics report that was asked for is written.
    ReportSaved,
    /// The one to send is in Home's own directory.
    ReportCollected,
    /// Neither, and why.
    ReportFailed(String),
    /// Sunday is on the internal disk now.
    Installed,
    /// It isn't, and why. The disk may have been erased.
    InstallFailed(String),
    /// The updater couldn't be started, and why.
    UpdateFailed(String),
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
    fn the_end_can_be_announced_and_called_off() {
        let run = std::env::temp_dir().join(format!("sunday-end-{}", std::process::id()));
        std::fs::create_dir_all(run.join("sunday-guard")).unwrap();
        assert_eq!(end(&run).unwrap(), None);
        announce_end(&run, Some(Duration::from_secs(60))).unwrap();
        let left = end(&run).unwrap().unwrap();
        assert!(left <= Duration::from_secs(60) && left > Duration::from_secs(50), "{left:?}");
        announce_end(&run, Some(Duration::ZERO)).unwrap();
        assert_eq!(end(&run).unwrap(), Some(Duration::ZERO));
        announce_end(&run, None).unwrap();
        announce_end(&run, None).unwrap();
        assert_eq!(end(&run).unwrap(), None);
        std::fs::remove_dir_all(run).unwrap();
    }

    #[test]
    fn messages_are_lines() {
        let mut lines = Vec::new();
        say(&mut lines, &Ask::Owned(true)).unwrap();
        say(&mut lines, &Ask::PowerOff).unwrap();
        say(&mut lines, &Ask::LockAfter(15)).unwrap();
        say(&mut lines, &Ask::SaveReport).unwrap();
        say(&mut lines, &Say::Failed { what: "sleep".into(), why: "two\nlines".into() }).unwrap();
        say(&mut lines, &Say::ReportFailed("full".into())).unwrap();
        say(&mut lines, &Ask::CollectReport).unwrap();
        say(&mut lines, &Say::ReportCollected).unwrap();
        say(&mut lines, &Ask::Install).unwrap();
        say(&mut lines, &Say::Installed).unwrap();
        say(&mut lines, &Say::InstallFailed("no disk".into())).unwrap();
        say(&mut lines, &Ask::Pairing(true)).unwrap();
        say(&mut lines, &Ask::Update).unwrap();
        say(&mut lines, &Say::UpdateFailed("no unit".into())).unwrap();
        say(&mut lines, &Ask::SleepAfter(Some(300))).unwrap();
        say(&mut lines, &Say::SleepsAfter(None)).unwrap();
        let lines = String::from_utf8(lines).unwrap();
        assert_eq!(
            lines,
            "{\"owned\":true}\n\"power_off\"\n{\"lock_after\":15}\n\"save_report\"\n{\"failed\":{\"what\":\"sleep\",\"why\":\"two\\nlines\"}}\n{\"report_failed\":\"full\"}\n\"collect_report\"\n\"report_collected\"\n\"install\"\n\"installed\"\n{\"install_failed\":\"no disk\"}\n{\"pairing\":true}\n\"update\"\n{\"update_failed\":\"no unit\"}\n{\"sleep_after\":300}\n{\"sleeps_after\":null}\n"
        );
        assert_eq!(serde_json::from_str::<Ask>(lines.lines().next().unwrap()).unwrap(), Ask::Owned(true));
    }
}
