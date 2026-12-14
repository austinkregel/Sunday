//! What Home and the guard say to each other (docs/decisions.md D30). The guard is the program
//! of this crate: the only one of Sunday's that runs as root. It keeps the device locked, puts
//! it to sleep and switches it off.
//!
//! It listens on a socket that only Home's user can connect to. Each message is a line of JSON.

pub mod backlight;

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Where it listens, below the directory for what runs: /run on the device.
pub fn socket(run: &Path) -> PathBuf {
    run.join("sunday-guard/home")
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
}

/// What the guard tells Home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Say {
    /// The first thing a Home hears, and again at each change.
    Locked(bool),
    /// The power button was pressed, and Home is on the screen.
    PowerButton,
    /// The device has slept, and is awake again.
    Awake,
    /// Something that was asked for can't be done.
    Failed { what: String, why: String },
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
        let mut lines = Vec::new();
        say(&mut lines, &Ask::Owned(true)).unwrap();
        say(&mut lines, &Ask::PowerOff).unwrap();
        say(&mut lines, &Say::Failed { what: "sleep".into(), why: "two\nlines".into() }).unwrap();
        let lines = String::from_utf8(lines).unwrap();
        assert_eq!(lines, "{\"owned\":true}\n\"power_off\"\n{\"failed\":{\"what\":\"sleep\",\"why\":\"two\\nlines\"}}\n");
        assert_eq!(serde_json::from_str::<Ask>(lines.lines().next().unwrap()).unwrap(), Ask::Owned(true));
    }
}
