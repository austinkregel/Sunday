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
use sunday_guard::{LOCK_CHOICES, SLEEP_CHOICES};

/// In the state directory.
const APPEARANCE: &str = "appearance";
const SOUNDS: &str = "sounds";
const BLUETOOTH: &str = "bluetooth";
const REPORTING: &str = "reporting";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Main,
    /// Settings › Sound.
    Sound,
    About,
    /// How soon the device locks, and how soon it then sleeps.
    Lock,
    Bluetooth,
    /// Settings › Bluetooth › Add a gamepad: it looks for them while this is shown.
    AddPad,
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
    SleepTimes,
    Bluetooth,
    /// What is paired, and adding to it.
    Pads,
    /// Gamepads nearby that can be paired.
    Found,
}

const GROUPS: usize = 11;

/// How much there is now of what comes and goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct There {
    pub wifi: bool,
    /// There is a Bluetooth adapter.
    pub bluetooth: bool,
    /// It is on.
    pub bluetooth_on: bool,
    /// Paired gamepads, and those found nearby.
    pub paired: usize,
    pub found: usize,
}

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
    Bluetooth,
    /// How soon it locks.
    Lock,
    TimeZone,
    /// Sunday's own updates (D50).
    Update,
    /// Whether the device reports to the server (D57).
    Reporting,
    /// Saving a diagnostics report, and beside it, sending one.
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
    /// Sleep by itself after this many seconds without use, or never.
    SleepAfter(Option<u32>),
    /// Whether Bluetooth is on.
    BluetoothOn,
    /// A paired gamepad, by its place in the list.
    Pad(usize),
    AddPad,
    /// One nearby, likewise.
    Found(usize),
}

impl Group {
    pub fn items(self, there: There) -> Vec<Item> {
        let fixed: &[Item] = match self {
            Group::Network => &[Item::Wifi],
            Group::Appearance => &[Item::ShowDate, Item::Hours24],
            Group::Account => &[Item::Account, Item::Server],
            Group::Device => &[Item::Sound, Item::Bluetooth, Item::Lock, Item::TimeZone, Item::Update, Item::Reporting, Item::Report, Item::Install, Item::Powerwash, Item::About],
            Group::Volume => &[Item::Volume],
            Group::Families => &[Item::Family(Family::Attention), Item::Family(Family::Service), Item::Family(Family::Feedback)],
            Group::LockTimes => &LOCK_TIMES,
            Group::SleepTimes => &SLEEP_TIMES,
            Group::Bluetooth => &[Item::BluetoothOn],
            Group::Pads => return (0..there.paired).map(Item::Pad).chain([Item::AddPad]).collect(),
            Group::Found => return (0..there.found).map(Item::Found).collect(),
        };
        fixed.to_vec()
    }
}

impl Page {
    /// The groups that can be moved to, in order. Without Wi-Fi there is no network to choose.
    pub fn groups(self, there: There) -> Vec<Group> {
        match self {
            Page::Main => there.wifi.then_some(Group::Network).into_iter().chain([Group::Appearance, Group::Account, Group::Device]).collect(),
            Page::Sound => vec![Group::Volume, Group::Families],
            Page::About => Vec::new(),
            Page::Lock => vec![Group::LockTimes, Group::SleepTimes],
            Page::Bluetooth => there.bluetooth.then_some(Group::Bluetooth).into_iter().chain(there.bluetooth_on.then_some(Group::Pads)).collect(),
            Page::AddPad => (there.bluetooth_on && there.found > 0).then_some(Group::Found).into_iter().collect(),
        }
    }

    /// The page that Esc goes back to, and the row it came from there.
    pub fn up(self) -> Option<(Page, Group, Item)> {
        match self {
            Page::Main => None,
            Page::Sound => Some((Page::Main, Group::Device, Item::Sound)),
            Page::About => Some((Page::Main, Group::Device, Item::About)),
            Page::Lock => Some((Page::Main, Group::Device, Item::Lock)),
            Page::Bluetooth => Some((Page::Main, Group::Device, Item::Bluetooth)),
            Page::AddPad => Some((Page::Bluetooth, Group::Pads, Item::AddPad)),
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

/// Likewise.
const SLEEP_TIMES: [Item; SLEEP_CHOICES.len()] = {
    let mut rows = [Item::Lock; SLEEP_CHOICES.len()];
    let mut at = 0;
    while at < rows.len() {
        rows[at] = Item::SleepAfter(SLEEP_CHOICES[at]);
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
    /// The keyboard is on the row's second button: Play beside a switch, Forget, or Send report.
    pub beside: bool,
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

/// The diagnostics report that was asked for last: onto the SUNDAY partition (docs/decisions.md
/// D19), or to the server (D51). The guard has it written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Report {
    #[default]
    None,
    Saving,
    Saved(jiff::Timestamp),
    /// The guard has it written, to send.
    Collecting,
    /// Home sends it.
    Sending,
    /// The server keeps it under this name.
    Sent { at: jiff::Timestamp, name: String },
    Failed(String),
}

impl Report {
    /// One at a time.
    pub fn is_going_on(&self) -> bool {
        matches!(self, Report::Saving | Report::Collecting | Report::Sending)
    }
}

impl Open {
    pub fn go(&mut self, page: Page) {
        *self = Open { page, ..Open::default() };
    }

    /// The row that the keyboard is on. When the list has become shorter, the last.
    pub fn item(&self, group: Group, there: There) -> Item {
        let items = group.items(there);
        items[self.at[group as usize].min(items.len() - 1)]
    }

    /// Which row of the group that is.
    pub fn index(&self, group: Group, there: There) -> usize {
        self.at[group as usize].min(group.items(there).len().saturating_sub(1))
    }

    /// The row the keyboard is on has moved in its list.
    pub fn keep(&mut self, group: Group, at: usize) {
        self.at[group as usize] = at;
    }

    /// Puts the keyboard on a row.
    pub fn at(&mut self, group: Group, item: Item, there: There) {
        self.at[group as usize] = group.items(there).iter().position(|i| *i == item).expect("the row is in its group");
        self.beside = false;
    }

    /// Up or down a row, or to the first or the last, without going round.
    pub fn step(&mut self, group: Group, to: Step, there: There) {
        let last = group.items(there).len() - 1;
        let at = &mut self.at[group as usize];
        *at = match to {
            Step::Up => (*at).min(last).saturating_sub(1),
            Step::Down => (*at + 1).min(last),
            Step::First => 0,
            Step::Last => last,
        };
        self.beside = false;
    }

    /// Where the page has a group with this row.
    pub fn group_of(&self, item: Item, there: There) -> Option<Group> {
        self.page.groups(there).into_iter().find(|group| group.items(there).contains(&item))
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

/// Whether Bluetooth is on. Off, until somebody turns it on.
pub fn bluetooth_remembered(state: &Path) -> bool {
    switch_remembered(state, BLUETOOTH, false)
}

/// Whether the device reports to the server. On, until somebody turns it off.
pub fn reporting_remembered(state: &Path) -> bool {
    switch_remembered(state, REPORTING, true)
}

pub fn remember_reporting(state: &Path, on: bool) -> std::io::Result<()> {
    write(state, REPORTING, &[("on", on)])
}

/// A file with one switch, which is as `first` until somebody changes it.
fn switch_remembered(state: &Path, file: &str, first: bool) -> bool {
    let mut on = first;
    for (name, value) in read(state, file) {
        match name.as_str() {
            "on" => on = value,
            _ => panic!("{} names {name:?}, which isn't a setting", state.join(file).display()),
        }
    }
    on
}

pub fn remember_bluetooth(state: &Path, on: bool) -> std::io::Result<()> {
    write(state, BLUETOOTH, &[("on", on)])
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

    const HERE: There = There { wifi: true, bluetooth: true, bluetooth_on: true, paired: 2, found: 0 };

    #[test]
    fn keeps_to_the_rows_of_a_group() {
        let mut open = Open::default();
        assert_eq!(open.item(Group::Device, HERE), Item::Sound);
        open.step(Group::Device, Step::Up, HERE);
        assert_eq!(open.item(Group::Device, HERE), Item::Sound);
        // One more than it has.
        for _ in Group::Device.items(HERE) {
            open.step(Group::Device, Step::Down, HERE);
        }
        assert_eq!(open.item(Group::Device, HERE), Item::About, "it stays on the last");
        assert_eq!(open.item(Group::Appearance, HERE), Item::ShowDate, "each group has its own");
        open.beside = true;
        open.step(Group::Device, Step::First, HERE);
        assert_eq!((open.item(Group::Device, HERE), open.beside), (Item::Sound, false));
        open.go(Page::Sound);
        assert_eq!(open.item(Group::Device, HERE), Item::Sound, "a page starts at the top");
        assert_eq!(open.group_of(Item::Family(Family::Service), HERE), Some(Group::Families));
        assert_eq!(open.group_of(Item::Wifi, HERE), None);
    }

    #[test]
    fn the_guards_choices_in_words() {
        let words: Vec<_> = Group::LockTimes.items(HERE).iter().map(|item| match item {
            Item::LockAfter(seconds) => duration(*seconds),
            other => panic!("{other:?}"),
        }).collect();
        assert_eq!(words, ["5 seconds", "15 seconds", "30 seconds", "1 minute", "15 minutes", "30 minutes"]);
    }

    #[test]
    fn the_times_to_sleep_after() {
        let words: Vec<_> = Group::SleepTimes.items(HERE).iter().map(|item| match item {
            Item::SleepAfter(after) => after.map_or("Never".to_owned(), duration),
            other => panic!("{other:?}"),
        }).collect();
        assert_eq!(words, ["5 minutes", "10 minutes", "30 minutes", "Never"]);
        assert_eq!(Page::Lock.groups(HERE), [Group::LockTimes, Group::SleepTimes]);
    }

    #[test]
    fn without_wifi_there_is_no_network_group() {
        assert_eq!(Page::Main.groups(HERE), [Group::Network, Group::Appearance, Group::Account, Group::Device]);
        assert_eq!(Page::Main.groups(There::default()), [Group::Appearance, Group::Account, Group::Device]);
    }

    #[test]
    fn gamepads_come_and_go() {
        let mut open = Open { page: Page::Bluetooth, ..Open::default() };
        assert_eq!(open.page.groups(HERE), [Group::Bluetooth, Group::Pads]);
        assert_eq!(open.page.groups(There { bluetooth_on: false, ..HERE }), [Group::Bluetooth]);
        assert_eq!(open.page.groups(There::default()), []);
        open.at(Group::Pads, Item::AddPad, HERE);
        assert_eq!(open.item(Group::Pads, HERE), Item::AddPad);
        let fewer = There { paired: 0, ..HERE };
        assert_eq!(open.item(Group::Pads, fewer), Item::AddPad, "the last there is");
        open.step(Group::Pads, Step::Up, fewer);
        assert_eq!(open.item(Group::Pads, HERE), Item::Pad(0));
        assert_eq!(Page::AddPad.groups(HERE), []);
        assert_eq!(Page::AddPad.groups(There { found: 1, ..HERE }), [Group::Found]);
    }

    #[test]
    fn is_remembered() {
        let state = temporary_directory("settings-remembered");
        assert_eq!(Appearance::remembered(&state), Appearance::default());
        assert_eq!(Families::remembered(&state), Families::default());
        assert!(!bluetooth_remembered(&state), "off on a new device");
        remember_bluetooth(&state, true).unwrap();
        assert!(bluetooth_remembered(&state));
        assert!(reporting_remembered(&state), "on on a new device");
        remember_reporting(&state, false).unwrap();
        assert!(!reporting_remembered(&state));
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
