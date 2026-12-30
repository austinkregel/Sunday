//! Choosing the time zone: which there are, which the person means, and remembering the one
//! that was chosen. Part of the model, but for the files at the end.
//!
//! Sunday asks no service on the network where the device is.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use sunday_kit::files;

/// What Buildroot installs, and every other Linux.
const DATA: &str = "/usr/share/zoneinfo";
/// In the state directory.
const FILE: &str = "time-zone";
/// As many as fit on a small external screen. A letter more finds the rest.
pub const MOST: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    /// "America/New_York"
    pub name: String,
    /// "New York"
    pub place: String,
    /// "United States · Eastern (most areas)"
    pub about: String,
}

/// The screen that asks.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Ask {
    pub typed: String,
    /// The row that Enter takes.
    pub at: usize,
    pub problem: Option<String>,
}

#[derive(Default)]
pub struct Zones {
    all: Vec<Zone>,
    pub ask: Option<Ask>,
    /// Chosen, and not yet remembered.
    chosen: Option<String>,
}

impl Zones {
    pub fn new(all: Vec<Zone>) -> Zones {
        Zones { all, ..Zones::default() }
    }

    pub fn open(&mut self) {
        self.ask = Some(Ask::default());
    }

    pub fn typed(&mut self, text: String) {
        self.ask = Some(Ask { typed: text, ..Ask::default() });
    }

    /// Those that have every word that was typed, and how many more there are than these.
    /// Places that begin with what was typed come first.
    pub fn found(&self) -> (Vec<&Zone>, usize) {
        let Some(ask) = &self.ask else { return (Vec::new(), 0) };
        let typed = plain(&ask.typed);
        let words: Vec<&str> = typed.split_whitespace().collect();
        if words.is_empty() {
            return (Vec::new(), 0);
        }
        let mut found: Vec<&Zone> = self.all.iter().filter(|zone| {
            let all = plain(&format!("{} {} {}", zone.name, zone.place, zone.about));
            words.iter().all(|word| all.contains(word))
        }).collect();
        found.sort_by_key(|zone| (!plain(&zone.place).starts_with(typed.trim()), &zone.place));
        let more = found.len().saturating_sub(MOST);
        found.truncate(MOST);
        (found, more)
    }

    pub fn step(&mut self, down: bool) {
        let last = self.found().0.len().saturating_sub(1);
        if let Some(ask) = &mut self.ask {
            ask.at = if down { (ask.at + 1).min(last) } else { ask.at.saturating_sub(1) };
        }
    }

    /// What Enter in the field takes.
    pub fn selected(&self) -> Option<String> {
        let at = self.ask.as_ref()?.at;
        self.found().0.get(at).map(|zone| zone.name.clone())
    }

    pub fn choose(&mut self, name: String) {
        self.chosen = Some(name);
    }

    pub fn take_chosen(&mut self) -> Option<String> {
        self.chosen.take()
    }

    pub fn failed(&mut self, why: String) {
        if let Some(ask) = &mut self.ask {
            ask.problem = Some(why);
        }
    }
}

/// As people type it: "new york" for "New_York".
fn plain(text: &str) -> String {
    text.to_lowercase().replace(['_', '/', '-'], " ")
}

/// The zones that the time zone data lists for people to choose from (zone.tab), with the
/// names of their countries (iso3166.tab).
pub fn load() -> Vec<Zone> {
    let read = |file: &str| fs::read_to_string(Path::new(DATA).join(file)).unwrap_or_else(|e| panic!("cannot read {DATA}/{file}: {e}"));
    list(&read("zone.tab"), &read("iso3166.tab"))
}

fn list(zones: &str, countries: &str) -> Vec<Zone> {
    fn lines(table: &str) -> impl Iterator<Item = Vec<&str>> {
        table.lines().filter(|line| !line.starts_with('#')).map(|line| line.split('\t').collect())
    }
    let countries: HashMap<&str, &str> = lines(countries).filter_map(|line| Some((*line.first()?, *line.get(1)?))).collect();
    let mut all: Vec<Zone> = lines(zones)
        .filter_map(|line| {
            let name = *line.get(2)?;
            let place = name.rsplit('/').next()?.replace('_', " ");
            let country = countries.get(line[0]).copied().unwrap_or(line[0]);
            let about = match line.get(3) {
                Some(part) => format!("{country} · {part}"),
                None => country.to_owned(),
            };
            Some(Zone { name: name.to_owned(), place, about })
        })
        .collect();
    all.push(Zone { name: "UTC".to_owned(), place: "UTC".to_owned(), about: "The same everywhere, all year".to_owned() });
    all
}

/// What the time zone data says about a zone.
pub fn data(name: &str) -> Result<Vec<u8>, String> {
    let path = Path::new(DATA).join(name);
    fs::read(&path).map_err(|e| format!("The time zone {name} can't be read from {}: {e}.", path.display()))
}

/// The zone that was chosen on this device.
pub fn remembered(state: &Path) -> Option<String> {
    let path = state.join(FILE);
    match fs::read_to_string(&path) {
        Ok(name) => Some(name.trim().to_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    }
}

pub fn remember(state: &Path, name: &str) -> Result<(), String> {
    files::replace(state, FILE, name.as_bytes()).map_err(|e| format!("The time zone can't be saved: {e}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;
    use crate::testing::temporary_directory;

    const ZONES: &str = "# comment\nDE\t+5230+01322\tEurope/Berlin\tmost of Germany\nUS\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\nUS\t+411745-0863730\tAmerica/Indiana/Knox\tCentral - IN (Starke)\nJP\t+353916+1394441\tAsia/Tokyo\n";
    const COUNTRIES: &str = "# comment\nDE\tGermany\nJP\tJapan\nUS\tUnited States\n";

    fn zones() -> Zones {
        let mut zones = Zones::new(list(ZONES, COUNTRIES));
        zones.open();
        zones
    }

    fn places(zones: &mut Zones, typed: &str) -> Vec<String> {
        zones.typed(typed.to_owned());
        zones.found().0.iter().map(|zone| zone.place.clone()).collect()
    }

    #[test]
    fn finds_places_and_countries() {
        let mut zones = zones();
        assert_eq!(places(&mut zones, ""), [""; 0]);
        assert_eq!(places(&mut zones, "new yo"), ["New York"]);
        assert_eq!(places(&mut zones, "GERM"), ["Berlin"]);
        assert_eq!(places(&mut zones, "united"), ["Knox", "New York"]);
        assert_eq!(places(&mut zones, "states eastern"), ["New York"]);
        assert_eq!(places(&mut zones, "utc"), ["UTC"]);
        assert_eq!(places(&mut zones, "atlantis"), [""; 0]);
        // A place that begins with it comes before one that only has it somewhere.
        assert_eq!(places(&mut zones, "k"), ["Knox", "New York", "Tokyo"]);
    }

    #[test]
    fn enter_takes_the_row_that_is_marked() {
        let mut zones = zones();
        assert_eq!(zones.selected(), None);
        zones.typed("united".into());
        zones.step(false);
        zones.step(true);
        zones.step(true);
        assert_eq!(zones.ask.as_ref().unwrap().at, 1, "it stays on the last");
        assert_eq!(zones.selected().as_deref(), Some("America/New_York"));
        zones.typed("atlantis".into());
        assert_eq!(zones.selected(), None);
    }

    /// Each one that can be chosen has to be one that the clock can show.
    #[test]
    fn the_clock_knows_every_zone_of_this_computer() {
        let all = load();
        assert!(all.len() > 300, "{}", all.len());
        for zone in all {
            Clock::of(&zone.name).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    #[test]
    fn is_remembered() {
        let state = temporary_directory("zones-remembered");
        assert_eq!(remembered(&state), None);
        remember(&state, "Asia/Tokyo").unwrap();
        remember(&state, "Europe/Berlin").unwrap();
        assert_eq!(remembered(&state).as_deref(), Some("Europe/Berlin"));
        assert!(remember(Path::new("/nowhere"), "UTC").is_err());
    }
}
