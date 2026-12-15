//! How loud the device is (the design's SoundSetting): from 0 to 100% in steps of 10, and off
//! without losing that. The volume keys change it, and Home shows it for a moment.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use iced::widget::{container, row, space};
use iced::{Element, Length};
use sunday_guard::Turn;
use sunday_kit::files;

use crate::Message;
use crate::icons::drawn;
use crate::style::tokens::{radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, styled};
use crate::widgets;

/// In the state directory.
const FILE: &str = "volume";
const STEP: u8 = 10;
/// The design's slider, which nobody can take hold of here.
const TRACK_WIDTH: f32 = 200.0;
const TRACK_HEIGHT: f32 = 4.0;
const ON: &[u8] = include_bytes!("../icons/volume.svg");
const OFF: &[u8] = include_bytes!("../icons/volume-off.svg");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    percent: u8,
    muted: bool,
}

impl Default for Volume {
    /// The design's, until somebody has heard the device.
    fn default() -> Volume {
        Volume { percent: 50, muted: false }
    }
}

impl Volume {
    /// What a volume key does.
    pub fn turn(&mut self, turn: Turn) {
        match turn {
            Turn::Off => self.muted = !self.muted,
            // Whoever turns it up wants to hear something.
            Turn::Up => *self = Volume { percent: (self.percent + STEP).min(100), muted: false },
            Turn::Down => self.percent = self.percent.saturating_sub(STEP),
        }
    }

    /// What the slider in Settings does: this, and on.
    pub fn set(&mut self, percent: u8) {
        assert!(percent <= 100 && percent.is_multiple_of(STEP), "the volume goes from 0 to 100 in steps of {STEP}, not to {percent}");
        *self = Volume { percent, muted: false };
    }

    pub fn percent(self) -> u8 {
        self.percent
    }

    /// From 0 to 1, or nothing if it is off.
    pub fn level(self) -> Option<f64> {
        (!self.muted && self.percent > 0).then(|| f64::from(self.percent) / 100.0)
    }

    fn parse(text: &str) -> Option<Volume> {
        let (percent, muted) = match text.trim().split_once(' ') {
            Some((percent, "off")) => (percent, true),
            Some(_) => return None,
            None => (text.trim(), false),
        };
        percent.parse().ok().filter(|percent| *percent <= 100).map(|percent| Volume { percent, muted })
    }

    pub fn remembered(state: &Path) -> Volume {
        let path = state.join(FILE);
        match fs::read_to_string(&path) {
            Ok(text) => Volume::parse(&text).unwrap_or_else(|| panic!("{} holds {text:?}, not a volume", path.display())),
            Err(e) if e.kind() == ErrorKind::NotFound => Volume::default(),
            Err(e) => panic!("cannot read {}: {e}", path.display()),
        }
    }

    pub fn remember(self, state: &Path) -> std::io::Result<()> {
        let text = format!("{}{}", self.percent, if self.muted { " off" } else { "" });
        files::replace(state, FILE, text.as_bytes())
    }
}

/// `problem`: why nothing can be heard.
pub fn notice<'a>(volume: Volume, problem: Option<String>) -> Element<'a, Message> {
    let p = PALETTE;
    let on = volume.level().is_some();
    let words = if on { format!("Volume {}%", volume.percent) } else { "Sound off".to_owned() };
    let below: Element<'a, Message> = match problem {
        Some(why) => styled(format!("Sunday can't play sounds: {why}."), ts::BODY).color(p.ink_muted).into(),
        None => {
            // The share is the container's own: one takes its width from what it holds, and
            // iced makes any FillPortion in there a plain Fill (Length::fluid), which halved
            // the track at every level but 0 and 100.
            let part = |width: Length, color| container(space().height(TRACK_HEIGHT)).width(width).style(filled(color, None, radius::FULL));
            let full = u16::from(volume.percent);
            let filled = (full > 0).then(|| part(Length::FillPortion(full), if on { p.accent } else { p.ink_muted }));
            let rest = (full < 100).then(|| part(Length::FillPortion(100 - full), p.line_strong));
            container(row![].push(filled).push(rest)).width(TRACK_WIDTH).padding([sp::S2, 0.0]).into()
        }
    };
    let picture = drawn(if on { ON } else { OFF }, size::ICON_SIZE, p.ink);
    widgets::notice(picture, words, below, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temporary_directory;

    #[test]
    fn the_keys() {
        let mut volume = Volume::default();
        let mut turn = |turn| {
            volume.turn(turn);
            volume.level()
        };
        assert_eq!(turn(Turn::Up), Some(0.6));
        assert_eq!(turn(Turn::Off), None);
        assert_eq!(turn(Turn::Down), None, "it stays off");
        assert_eq!(turn(Turn::Off), Some(0.5), "and is as it was turned");
        assert_eq!(turn(Turn::Off), None);
        assert_eq!(turn(Turn::Up), Some(0.6));
        for _ in 0..9 {
            turn(Turn::Up);
        }
        assert_eq!(turn(Turn::Up), Some(1.0));
        for _ in 0..12 {
            turn(Turn::Down);
        }
        assert_eq!(turn(Turn::Down), None);
        assert_eq!(turn(Turn::Up), Some(0.1));
    }

    #[test]
    fn the_slider() {
        let mut volume = Volume { percent: 70, muted: true };
        volume.set(40);
        assert_eq!(volume.level(), Some(0.4), "it is on again");
        volume.set(0);
        assert_eq!((volume.level(), volume.percent()), (None, 0));
    }

    #[test]
    #[should_panic(expected = "steps of 10")]
    fn the_slider_keeps_to_its_steps() {
        Volume::default().set(45);
    }

    #[test]
    fn is_remembered() {
        let state = temporary_directory("volume");
        assert_eq!(Volume::remembered(&state), Volume::default());
        for volume in [Volume { percent: 70, muted: true }, Volume { percent: 0, muted: false }] {
            volume.remember(&state).unwrap();
            assert_eq!(Volume::remembered(&state), volume);
        }
        for damaged in ["", "loud", "101", "50 on", "50 off now"] {
            assert_eq!(Volume::parse(damaged), None, "{damaged:?}");
        }
    }
}
