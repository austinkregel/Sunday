//! The top bar clock, in the time zone that was chosen (zones.rs), or else the system's
//! (/etc/localtime or TZ).

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The design's default clock: date on, 24-hour, no seconds ("Tue 8 Dec · 14:05").
const FORMAT: &str = "%a %-d %b · %H:%M";

pub struct Clock {
    tz: TimeZone,
    /// Nobody has chosen the zone, so the clock names it: on the device it is UTC.
    names_zone: bool,
}

impl Clock {
    /// Loads the system time zone. A missing or unreadable zone stops the program
    /// rather than showing UTC as if it were local time.
    pub fn system() -> Clock {
        match TimeZone::try_system() {
            Ok(tz) => Clock { tz, names_zone: true },
            Err(e) => panic!("cannot load the system time zone: {e}"),
        }
    }

    pub fn of(zone: &str) -> Result<Clock, String> {
        let tz = TimeZone::get(zone).map_err(|e| e.to_string())?;
        Ok(Clock { tz, names_zone: false })
    }

    pub fn label(&self, now: Timestamp) -> String {
        let format = if self.names_zone { format!("{FORMAT} %Z") } else { FORMAT.to_owned() };
        now.to_zoned_datetime(self.tz.clone()).strftime(&format).to_string()
    }

    /// Where it shows the time: "Berlin time", or "UTC".
    pub fn place(&self) -> String {
        match self.tz.iana_name() {
            Some(name) if name.contains('/') && !name.starts_with("Etc/") => format!("{} time", name.rsplit('/').next().expect("there is always one").replace('_', " ")),
            Some(name) => name.trim_start_matches("Etc/").to_owned(),
            None => "the system's time".to_owned(),
        }
    }

    #[cfg(test)]
    pub fn utc() -> Clock {
        Clock { tz: TimeZone::UTC, names_zone: true }
    }

    /// The time of day alone, for "Last tried 14:08".
    pub fn time(&self, at: Timestamp) -> String {
        at.to_zoned_datetime(self.tz.clone()).strftime("%H:%M").to_string()
    }

    /// When something was last there: the time if that was today, else how many days
    /// ago ("last seen 14:02", "last seen 3 days ago").
    pub fn last_seen(&self, at: Timestamp, now: Timestamp) -> String {
        let day = |t: Timestamp| t.to_zoned_datetime(self.tz.clone()).date();
        match (day(now) - day(at)).get_days() {
            ..=0 => self.time(at),
            1 => "1 day ago".to_owned(),
            days => format!("{days} days ago"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_which_zone_it_shows_until_one_is_chosen() {
        let now: Timestamp = "2026-12-12T15:00:00Z".parse().unwrap();
        assert_eq!((Clock::utc().label(now), Clock::utc().place()), ("Sat 12 Dec · 15:00 UTC".to_owned(), "UTC".to_owned()));
        let clock = Clock::of("America/New_York").unwrap();
        assert_eq!((clock.label(now), clock.place()), ("Sat 12 Dec · 10:00".to_owned(), "New York time".to_owned()));
        assert!(Clock::of("Nowhere/Atlantis").is_err());
    }

    #[test]
    fn last_seen() {
        let clock = Clock { tz: TimeZone::fixed(jiff::tz::offset(-5)), names_zone: false };
        let now: Timestamp = "2026-12-12T15:00:00Z".parse().unwrap();
        for (at, words) in [
            ("2026-12-12T14:02:00Z", "09:02"),
            // 23:30 the evening before, in the device's zone.
            ("2026-12-12T04:30:00Z", "1 day ago"),
            ("2026-12-09T15:00:00Z", "3 days ago"),
            ("2026-10-12T15:00:00Z", "61 days ago"),
        ] {
            assert_eq!(clock.last_seen(at.parse().unwrap(), now), words, "{at}");
        }
    }
}
