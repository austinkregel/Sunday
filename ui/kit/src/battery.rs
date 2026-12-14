//! What a person has to know about the battery, wherever they are (the design's BatteryNotice).
//! It is the only thing that Sunday draws over a session, because an empty battery ends them
//! all. Each program draws it over itself.
//!
//! sunday-guard switches the device off when the battery is empty, and says when.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use iced::futures::Stream;
use iced::futures::channel::mpsc::unbounded;
use iced::Element;
pub use sunday_guard::battery::{Charge, Reading};
use sunday_guard::battery::{Battery, CRITICAL, DIRECTORY, LOW};
use sunday_guard::end;

use crate::environment::required;
use crate::icons::{Icon, icon};
use crate::style::tokens::{size, text_style as ts};
use crate::style::{PALETTE, styled};
use crate::threads::AbortOnPanic;
use crate::widgets;

/// How often the battery is asked, and the file that says when the device switches off.
const LOOK: Duration = Duration::from_secs(1);
const LOW_FOR: Duration = Duration::from_secs(10);
const CANCELLED_FOR: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// With the percentage, like the others.
    Low(u8),
    Critical(u8),
    /// The device switches off in so many seconds.
    Ending(u8, u64),
    /// It doesn't after all.
    Cancelled(u8),
}

/// What is there now. The reading is missing without a battery, and while it can't be read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct News {
    pub reading: Option<Reading>,
    pub notice: Option<Notice>,
}

/// Reports what is there, and again each time it is something else.
pub fn start() -> impl Stream<Item = News> + use<> {
    let (to, news) = unbounded();
    let run = PathBuf::from(required("SUNDAY_RUN"));
    thread::Builder::new()
        .name("battery".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            let mut look = Look { run, failed: None };
            let mut watch = Watch::default();
            let mut told = None;
            // Until the program ends.
            loop {
                let reading = look.reading();
                let now = News { reading, notice: watch.see(reading, look.end(), Instant::now()) };
                if told != Some(now) && to.unbounded_send(now).is_err() {
                    return;
                }
                told = Some(now);
                thread::sleep(LOOK);
            }
        })
        .expect("cannot start the battery's thread");
    news
}

struct Look {
    run: PathBuf,
    /// Why it couldn't be read the last time, so that the log has it once.
    failed: Option<String>,
}

impl Look {
    fn reading(&mut self) -> Option<Reading> {
        let reading = Battery::find(Path::new(DIRECTORY)).and_then(|battery| battery.map(|battery| battery.read()).transpose());
        let why = reading.as_ref().err().map(ToString::to_string);
        if let Some(why) = why.as_ref().filter(|_| why != self.failed) {
            log::error!("the battery: {why}");
        }
        self.failed = why;
        reading.ok().flatten()
    }

    fn end(&self) -> Option<Duration> {
        end(&self.run).unwrap_or_else(|e| {
            log::error!("when the device switches off: {e}");
            None
        })
    }
}

/// Which notice there is, from one look to the next.
#[derive(Default)]
struct Watch {
    /// The battery was above "low" or on the charger the last time.
    was_fine: bool,
    low_until: Option<Instant>,
    empties: bool,
    ending: bool,
    cancelled_until: Option<Instant>,
}

impl Watch {
    fn see(&mut self, reading: Option<Reading>, ends: Option<Duration>, now: Instant) -> Option<Notice> {
        let Reading { percent, charge } = reading?;
        if let Some(left) = ends {
            self.ending = true;
            return Some(Notice::Ending(percent, left.as_millis().div_ceil(1000) as u64));
        }
        // When it doesn't say, it is as before.
        let empties = if charge == Charge::Unknown { self.empties } else { charge == Charge::Discharging };
        self.empties = empties;
        if std::mem::take(&mut self.ending) && !empties {
            self.cancelled_until = Some(now + CANCELLED_FOR);
        }
        let was_fine = std::mem::replace(&mut self.was_fine, !empties || percent > LOW);
        if self.was_fine {
            self.low_until = None;
            return self.cancelled_until.filter(|until| now < *until).map(|_| Notice::Cancelled(percent));
        }
        self.cancelled_until = None;
        if percent <= CRITICAL {
            self.low_until = None;
            return Some(Notice::Critical(percent));
        }
        // Only as it falls that low, not in each program that starts later.
        if was_fine {
            self.low_until = Some(now + LOW_FOR);
        }
        self.low_until.filter(|until| now < *until).map(|_| Notice::Low(percent))
    }
}

/// The notice that a program shows.
#[derive(Debug, Default)]
pub struct Shown {
    now: Option<Notice>,
    /// The person has closed this one. It stays closed until it is about something else.
    closed: Option<Notice>,
}

impl Shown {
    pub fn hear(&mut self, notice: Option<Notice>) {
        let same = |a: Option<Notice>, b: Option<Notice>| a.map(|n| std::mem::discriminant(&n)) == b.map(|n| std::mem::discriminant(&n));
        if !same(self.closed, notice) {
            self.closed = None;
        }
        self.now = notice;
    }

    /// The person has seen it. The countdown can't be closed, nor what ends by itself at once.
    pub fn close(&mut self) {
        if let Some(Notice::Low(_) | Notice::Critical(_)) = self.now {
            self.closed = self.now;
        }
    }

    pub fn notice(&self) -> Option<Notice> {
        self.now.filter(|_| self.closed.is_none())
    }
}

/// A first sentence that says what is happening, and one that says what to do.
pub fn words(notice: Notice) -> (String, String) {
    match notice {
        Notice::Low(percent) => (format!("Battery low ({percent}%)."), "Plug in when you can.".to_owned()),
        Notice::Critical(percent) => (format!("Battery almost empty ({percent}%)."), "Plug in the charger now.".to_owned()),
        Notice::Ending(percent, left) => (
            format!("Shutting down in {}:{:02}.", left / 60, left % 60),
            format!("Battery at {percent}%. Plug in the charger to stay on. Your machines keep running."),
        ),
        Notice::Cancelled(percent) => ("Shutdown cancelled.".to_owned(), format!("Charging, {percent}%.")),
    }
}

/// The notice itself, for `widgets::notices`. It takes no key. A program closes it on Esc too,
/// and lets the key go where it would go without it (D22).
pub fn view<'a, M: Clone + 'a>(notice: Notice, close: Option<M>) -> Element<'a, M> {
    let p = PALETTE;
    let (glyph, color, closes) = match notice {
        Notice::Low(_) => (Icon::BatteryLow, p.ink, true),
        Notice::Critical(_) => (Icon::BatteryEmpty, p.status_error, true),
        Notice::Ending(..) => (Icon::BatteryEmpty, p.status_error, false),
        Notice::Cancelled(_) => (Icon::BatteryCharging, p.accent, false),
    };
    let (strong, more) = words(notice);
    widgets::notice(icon(glyph, size::ICON_SIZE, color), strong, styled(more, ts::BODY).color(p.ink_muted), close.filter(|_| closes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(percent: u8, charge: Charge) -> Option<Reading> {
        Some(Reading { percent, charge })
    }

    fn falls(watch: &mut Watch, percent: u8, now: Instant) -> Option<Notice> {
        watch.see(at(percent, Charge::Discharging), None, now)
    }

    #[test]
    fn says_low_for_a_while_and_critical_until_the_charger() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut watch = Watch::default();
        assert_eq!(falls(&mut watch, 21, start), None);
        assert_eq!(falls(&mut watch, 20, after(1)), Some(Notice::Low(20)));
        assert_eq!(falls(&mut watch, 19, after(10)), Some(Notice::Low(19)));
        assert_eq!(falls(&mut watch, 19, after(11)), None);
        assert_eq!(falls(&mut watch, 10, after(100)), Some(Notice::Critical(10)));
        assert_eq!(falls(&mut watch, 9, after(900)), Some(Notice::Critical(9)));
        assert_eq!(falls(&mut watch, 11, after(901)), None, "low was said already");
        assert_eq!(watch.see(at(9, Charge::Charging), None, after(902)), None);
        assert_eq!(watch.see(None, None, after(903)), None);

        assert_eq!(falls(&mut watch, 20, after(1000)), Some(Notice::Low(20)));
        assert_eq!(watch.see(at(20, Charge::Unknown), None, after(1020)), None);
        assert_eq!(falls(&mut watch, 20, after(1021)), None, "it was the same battery all along");
    }

    #[test]
    fn a_program_that_starts_later_says_only_what_matters_now() {
        let now = Instant::now();
        assert_eq!(falls(&mut Watch::default(), 15, now), None);
        assert_eq!(falls(&mut Watch::default(), 8, now), Some(Notice::Critical(8)));
    }

    #[test]
    fn counts_down_and_is_cancelled_by_the_charger() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut watch = Watch::default();
        let left = |millis| Some(Duration::from_millis(millis));
        assert_eq!(watch.see(at(3, Charge::Discharging), left(59_900), start), Some(Notice::Ending(3, 60)));
        assert_eq!(watch.see(at(3, Charge::Discharging), left(0), after(60)), Some(Notice::Ending(3, 0)));
        assert_eq!(watch.see(at(3, Charge::Charging), None, after(61)), Some(Notice::Cancelled(3)));
        assert_eq!(watch.see(at(3, Charge::Charging), None, after(64)), Some(Notice::Cancelled(3)));
        assert_eq!(watch.see(at(3, Charge::Charging), None, after(65)), None);
        assert_eq!(words(Notice::Ending(3, 60)).0, "Shutting down in 1:00.");
        assert_eq!(words(Notice::Ending(3, 9)).0, "Shutting down in 0:09.");
    }

    #[test]
    fn a_closed_one_stays_closed_until_the_next_step() {
        let mut shown = Shown::default();
        shown.hear(Some(Notice::Critical(10)));
        assert_eq!(shown.notice(), Some(Notice::Critical(10)));
        shown.close();
        assert_eq!(shown.notice(), None);
        shown.hear(Some(Notice::Critical(9)));
        assert_eq!(shown.notice(), None);
        shown.hear(Some(Notice::Ending(3, 60)));
        shown.close();
        assert_eq!(shown.notice(), Some(Notice::Ending(3, 60)), "this one stays");
        shown.hear(None);
        shown.hear(Some(Notice::Critical(9)));
        assert_eq!(shown.notice(), Some(Notice::Critical(9)), "the charger was there in between");
    }
}
