//! The top bar clock, in the system time zone (/etc/localtime or TZ).

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The design's default clock: date on, 24-hour, no seconds ("Tue 8 Dec · 14:05").
const FORMAT: &str = "%a %-d %b · %H:%M";

pub struct Clock {
    tz: TimeZone,
}

impl Clock {
    /// Loads the system time zone. A missing or unreadable zone stops the program
    /// rather than showing UTC as if it were local time.
    pub fn system() -> Clock {
        match TimeZone::try_system() {
            Ok(tz) => Clock { tz },
            Err(e) => panic!("cannot load the system time zone: {e}"),
        }
    }

    pub fn label(&self, now: Timestamp) -> String {
        now.to_zoned_datetime(self.tz.clone()).strftime(FORMAT).to_string()
    }
}
