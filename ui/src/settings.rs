//! Settings (the design's Settings, AppearanceSetting and SoundSetting): which page is open,
//! where the keyboard is on it, and the settings the device keeps. Part of the model, but for
//! the files at the end.
//!
//! Each group of rows is one stop for Tab; the arrow keys move between its rows.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use sunday_kit::environment::required;
use sunday_kit::files;

use crate::cues::Family;
use sunday_guard::LOCK_CHOICES;

/// In the state directory.
const APPEARANCE: &str = "appearance";
const SOUNDS: &str = "sounds";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Main,
    /// Settings › Sound.
    Sound,
    About,
    /// How soon the device locks.
    Lock,
}

/// A group of rows under a heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Network,
    Appearance,
    Account,
    Device,
    Volume,
    Families,
    LockTimes,
}

const GROUPS: usize = 7;

/// A row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Wifi,
    ShowDate,
    Hours24,
    /// Who is signed in, and signing out.
    Account,
    Server,
    Sound,
    /// How soon it locks.
    Lock,
    TimeZone,
    /// Saving a diagnostics report.
    Report,
    /// Installing Sunday onto this computer's disk (D39).
    Install,
    /// Asking for a powerwash.
    Powerwash,
    About,
    Volume,
    Family(Family),
    /// Lock after this many seconds without use.
    LockAfter(u32),
}

impl Group {
    pub fn items(self) -> &'static [Item] {
        match self {
            Group::Network => &[Item::Wifi],
            Group::Appearance => &[Item::ShowDate, Item::Hours24],
            Group::Account => &[Item::Account, Item::Server],
            Group::Device => &[Item::Sound, Item::Lock, Item::TimeZone, Item::Report, Item::Install, Item::Powerwash, Item::About],
            Group::Volume => &[Item::Volume],
            Group::Families => &[Item::Family(Family::Attention), Item::Family(Family::Service), Item::Family(Family::Feedback)],
            Group::LockTimes => &LOCK_TIMES,
        }
    }
}

impl Page {
    /// The groups that can be moved to, in order. Without Wi-Fi there is no network to choose.
    pub fn groups(self, wifi: bool) -> Vec<Group> {
        match self {
            Page::Main => wifi.then_some(Group::Network).into_iter().chain([Group::Appearance, Group::Account, Group::Device]).collect(),
            Page::Sound => vec![Group::Volume, Group::Families],
            Page::About => Vec::new(),
            Page::Lock => vec![Group::LockTimes],
        }
    }

    /// The page that Esc goes back to, and the row it came from there.
    pub fn up(self) -> Option<(Group, Item)> {
        match self {
            Page::Main => None,
            Page::Sound => Some((Group::Device, Item::Sound)),
            Page::About => Some((Group::Device, Item::About)),
            Page::Lock => Some((Group::Device, Item::Lock)),
        }
    }
}

/// The guard's choices, as rows.
const LOCK_TIMES: [Item; LOCK_CHOICES.len()] = {
    let mut rows = [Item::Lock; LOCK_CHOICES.len()];
    let mut at = 0;
    while at < rows.len() {
        rows[at] = Item::LockAfter(LOCK_CHOICES[at]);
        at += 1;
    }
    rows
};

/// "15 seconds", "1 minute".
pub fn duration(seconds: u32) -> String {
    match seconds {
        60 => "1 minute".to_owned(),
        s if s % 60 == 0 => format!("{} minutes", s / 60),
        s => format!("{s} seconds"),
    }
}

/// Settings, while they are open.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Open {
    pub page: Page,
    /// The row of each group that the keyboard is on.
    at: [usize; GROUPS],
    /// The keyboard is on the Play button of the row, not on its switch.
    pub play: bool,
    /// A question about it lies over the page.
    pub asking: Option<Question>,
    /// What is typed in the question's field: the word that confirms an install.
    pub typed: String,
}

/// What is asked before it is done (Dialog).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    SignOut,
    ChangeServer,
    /// Restart, and ask at the keyboard then.
    Powerwash,
    /// Erase the internal disk and put Sunday on it, once the word is typed.
    Install,
}

/// The diagnostics report that was asked for last (docs/decisions.md D19). The guard has it
/// written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Report {
    #[default]
    None,
    Saving,
    Saved(jiff::Timestamp),
    Failed(String),
}

impl Open {
    pub fn go(&mut self, page: Page) {
        *self = Open { page, ..Open::default() };
    }

    pub fn item(&self, group: Group) -> Item {
        group.items()[self.at[group as usize]]
    }

    /// Puts the keyboard on a row.
    pub fn at(&mut self, group: Group, item: Item) {
        self.at[group as usize] = group.items().iter().position(|i| *i == item).expect("the row is in its group");
        self.play = false;
    }

    /// Up or down a row, or to the first or the last, without going round.
    pub fn step(&mut self, group: Group, to: Step) {
        let last = group.items().len() - 1;
        let at = &mut self.at[group as usize];
        *at = match to {
            Step::Up => at.saturating_sub(1),
            Step::Down => (*at + 1).min(last),
            Step::First => 0,
            Step::Last => last,
        };
        self.play = false;
    }

    /// Where the page has a group with this row.
    pub fn group_of(&self, item: Item, wifi: bool) -> Option<Group> {
        self.page.groups(wifi).into_iter().find(|group| group.items().contains(&item))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    First,
    Last,
}

/// How the top bar writes the date and time. Both on, as the design has it, until changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Appearance {
    pub date: bool,
    pub hours24: bool,
}

impl Default for Appearance {
    fn default() -> Appearance {
        Appearance { date: true, hours24: true }
    }
}

impl Appearance {
    pub fn remembered(state: &Path) -> Appearance {
        let mut look = Appearance::default();
        for (name, on) in read(state, APPEARANCE) {
            match name.as_str() {
                "date" => look.date = on,
                "24-hour" => look.hours24 = on,
                _ => panic!("{} names {name:?}, which isn't a setting", state.join(APPEARANCE).display()),
            }
        }
        look
    }

    pub fn remember(self, state: &Path) -> std::io::Result<()> {
        write(state, APPEARANCE, &[("date", self.date), ("24-hour", self.hours24)])
    }
}

/// Which families of sounds play. All that Sunday has are on, until changed (SoundSetting).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Families {
    attention: bool,
    service: bool,
    feedback: bool,
}

impl Default for Families {
    fn default() -> Families {
        Families { attention: true, service: true, feedback: true }
    }
}

impl Families {
    pub fn plays(self, family: Family) -> bool {
        match family {
            Family::Attention => self.attention,
            Family::Service => self.service,
            Family::Feedback => self.feedback,
        }
    }

    pub fn flip(&mut self, family: Family) {
        let on = match family {
            Family::Attention => &mut self.attention,
            Family::Service => &mut self.service,
            Family::Feedback => &mut self.feedback,
        };
        *on = !*on;
    }

    pub fn remembered(state: &Path) -> Families {
        let mut families = Families::default();
        for (name, on) in read(state, SOUNDS) {
            let family = Family::ALL.into_iter().find(|f| f.name() == name);
            let family = family.unwrap_or_else(|| panic!("{} names {name:?}, which isn't a family of sounds", state.join(SOUNDS).display()));
            if families.plays(family) != on {
                families.flip(family);
            }
        }
        families
    }

    pub fn remember(self, state: &Path) -> std::io::Result<()> {
        let lines: Vec<_> = Family::ALL.into_iter().map(|f| (f.name(), self.plays(f))).collect();
        write(state, SOUNDS, &lines)
    }
}

/// The lines of a file of settings, "name on" or "name off". A setting that isn't in it is as
/// it starts. A line that isn't one of those stops the program: the file is damaged.
fn read(state: &Path, file: &str) -> Vec<(String, bool)> {
    let path = state.join(file);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    };
    text.lines()
        .map(|line| match line.rsplit_once(' ') {
            Some((name, "on")) => (name.to_owned(), true),
            Some((name, "off")) => (name.to_owned(), false),
            _ => panic!("{} has {line:?}, not a setting that is on or off", path.display()),
        })
        .collect()
}

fn write(state: &Path, file: &str, settings: &[(&str, bool)]) -> std::io::Result<()> {
    let text: String = settings.iter().map(|(name, on)| format!("{name} {}\n", if *on { "on" } else { "off" })).collect();
    files::replace(state, file, text.as_bytes())
}

/// The image's version, from os-release (sunday-ui.service reads it).
const VERSION_VAR: &str = "IMAGE_VERSION";

/// What About this device shows.
#[derive(Debug, Clone)]
pub struct About {
    /// The image's version (IMAGE_VERSION, which the build writes into os-release).
    pub version: String,
    /// The device's name on the network, or why it can't be read.
    pub name: Result<String, String>,
    /// Who made it and what it is, or why that can't be read.
    pub hardware: Result<String, String>,
}

impl About {
    pub fn read() -> About {
        let line = |path: &str| fs::read_to_string(path).map(|text| text.trim().to_owned()).map_err(|e| format!("{path}: {e}"));
        let hardware = line("/sys/class/dmi/id/sys_vendor").and_then(|maker| line("/sys/class/dmi/id/product_name").map(|product| format!("{maker} {product}")));
        About { version: required(VERSION_VAR), name: line("/proc/sys/kernel/hostname"), hardware }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temporary_directory;

    #[test]
    fn keeps_to_the_rows_of_a_group() {
        let mut open = Open::default();
        assert_eq!(open.item(Group::Device), Item::Sound);
        open.step(Group::Device, Step::Up);
        assert_eq!(open.item(Group::Device), Item::Sound);
        // One more than it has.
        for _ in Group::Device.items() {
            open.step(Group::Device, Step::Down);
        }
        assert_eq!(open.item(Group::Device), Item::About, "it stays on the last");
        assert_eq!(open.item(Group::Appearance), Item::ShowDate, "each group has its own");
        open.play = true;
        open.step(Group::Device, Step::First);
        assert_eq!((open.item(Group::Device), open.play), (Item::Sound, false));
        open.go(Page::Sound);
        assert_eq!(open.item(Group::Device), Item::Sound, "a page starts at the top");
        assert_eq!(open.group_of(Item::Family(Family::Service), true), Some(Group::Families));
        assert_eq!(open.group_of(Item::Wifi, true), None);
    }

    #[test]
    fn the_guards_choices_in_words() {
        let words: Vec<_> = Group::LockTimes.items().iter().map(|item| match item {
            Item::LockAfter(seconds) => duration(*seconds),
            other => panic!("{other:?}"),
        }).collect();
        assert_eq!(words, ["5 seconds", "15 seconds", "30 seconds", "1 minute", "15 minutes", "30 minutes"]);
    }

    #[test]
    fn without_wifi_there_is_no_network_group() {
        assert_eq!(Page::Main.groups(true), [Group::Network, Group::Appearance, Group::Account, Group::Device]);
        assert_eq!(Page::Main.groups(false), [Group::Appearance, Group::Account, Group::Device]);
    }

    #[test]
    fn is_remembered() {
        let state = temporary_directory("settings-remembered");
        assert_eq!(Appearance::remembered(&state), Appearance::default());
        assert_eq!(Families::remembered(&state), Families::default());
        let look = Appearance { date: false, hours24: true };
        look.remember(&state).unwrap();
        assert_eq!(Appearance::remembered(&state), look);
        let mut families = Families::default();
        families.flip(Family::Service);
        families.remember(&state).unwrap();
        assert_eq!(Families::remembered(&state), families);
        assert!(!Families::remembered(&state).plays(Family::Service));
        assert_eq!(fs::read_to_string(state.join(SOUNDS)).unwrap(), "attention on\nservice off\nfeedback on\n");
    }

    #[test]
    fn a_setting_that_isnt_written_is_as_it_starts() {
        let state = temporary_directory("settings-partly");
        fs::write(state.join(APPEARANCE), "24-hour off\n").unwrap();
        assert_eq!(Appearance::remembered(&state), Appearance { date: true, hours24: false });
    }

    #[test]
    #[should_panic(expected = "not a setting that is on or off")]
    fn a_damaged_file_stops_it() {
        let state = temporary_directory("settings-damaged");
        fs::write(state.join(SOUNDS), "attention maybe\n").unwrap();
        Families::remembered(&state);
    }

    #[test]
    #[should_panic(expected = "isn't a family of sounds")]
    fn an_unknown_family_stops_it() {
        let state = temporary_directory("settings-unknown");
        fs::write(state.join(SOUNDS), "prompt on\n").unwrap();
        Families::remembered(&state);
    }
}
