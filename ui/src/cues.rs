//! Which sound goes with what happens (docs/decisions.md D22 and the design's README, "Sound").
//! All of them are Chime's. A sound never says anything that the screen doesn't, so while a
//! session is on it, there are only those for the battery and for the session itself.

use crate::battery::{Charge, News, Notice};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    ChargerConnected,
    ChargerDisconnected,
    BatteryLow,
    /// Also when the device is about to switch off.
    BatteryCritical,
    NetworkThere,
    NetworkLost,
    JoinFailed,
    ServerLost,
    ServerBack,
    SignedIn,
    SignInFailed,
    SessionConnected,
    SessionDropped,
}

/// The families of Chime's sounds that Sunday plays, which can each be turned off (SoundSetting).
/// Chime's System and Prompt aren't here: Sunday plays none of their sounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Attention,
    Service,
    Feedback,
}

impl Family {
    pub const ALL: [Family; 3] = [Family::Attention, Family::Service, Family::Feedback];

    /// As Chime names it, lower case.
    pub fn name(self) -> &'static str {
        match self {
            Family::Attention => "attention",
            Family::Service => "service",
            Family::Feedback => "feedback",
        }
    }

    /// What Play plays for it.
    pub fn sample(self) -> Cue {
        match self {
            Family::Attention => Cue::BatteryLow,
            Family::Service => Cue::NetworkThere,
            Family::Feedback => Cue::SignedIn,
        }
    }
}

impl Cue {
    /// Which family it is in, as the rows of SoundSetting say.
    pub fn family(self) -> Family {
        use Cue::*;
        match self {
            ChargerConnected | ChargerDisconnected | BatteryLow | BatteryCritical => Family::Attention,
            NetworkThere | NetworkLost | ServerLost | ServerBack | SessionDropped => Family::Service,
            SignedIn | SignInFailed | JoinFailed | SessionConnected => Family::Feedback,
        }
    }

    /// The name in Chime's sound theme.
    pub fn name(self) -> &'static str {
        match self {
            Cue::ChargerConnected => "power-plug",
            Cue::ChargerDisconnected => "power-unplug",
            Cue::BatteryLow => "battery-low",
            Cue::BatteryCritical => "battery-caution",
            Cue::NetworkThere => "network-connectivity-established",
            Cue::NetworkLost => "network-connectivity-lost",
            Cue::JoinFailed | Cue::SignInFailed => "dialog-error",
            Cue::ServerLost | Cue::SessionDropped => "chime-sync-fail",
            Cue::ServerBack => "chime-sync-done",
            Cue::SignedIn | Cue::SessionConnected => "chime-success",
        }
    }

    /// Whether it is for Home's screens only. What is missed there isn't played later.
    pub fn only_on_home(self) -> bool {
        use Cue::*;
        !matches!(self, ChargerConnected | ChargerDisconnected | BatteryLow | BatteryCritical | SessionConnected)
    }
}

/// What there is to hear about the battery.
#[derive(Debug, Default)]
pub struct Battery {
    /// The last that was known.
    on_charger: Option<bool>,
    notice: Option<Notice>,
}

impl Battery {
    pub fn hear(&mut self, news: News) -> Option<Cue> {
        let before = std::mem::replace(&mut self.notice, news.notice);
        let on_charger = news.reading.and_then(|reading| match reading.charge {
            Charge::Charging | Charge::Full | Charge::NotCharging => Some(true),
            Charge::Discharging => Some(false),
            Charge::Unknown => None,
        });
        if let Some(now) = on_charger
            && self.on_charger.replace(now).is_some_and(|before| before != now)
        {
            // It is as empty as it was, and that has been heard.
            return Some(if now { Cue::ChargerConnected } else { Cue::ChargerDisconnected });
        }
        match (news.notice?, before) {
            (Notice::Low(_), Some(Notice::Low(_))) => None,
            (Notice::Low(_), _) => Some(Cue::BatteryLow),
            // A countdown that the guard gave up, as when it was started again.
            (Notice::Critical(_), Some(Notice::Critical(_) | Notice::Ending(..))) => None,
            (Notice::Ending(..), Some(Notice::Ending(..))) | (Notice::Cancelled(_), _) => None,
            (Notice::Critical(_) | Notice::Ending(..), _) => Some(Cue::BatteryCritical),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::Reading;

    #[test]
    fn each_step_of_the_battery_is_heard_once() {
        let mut battery = Battery::default();
        let mut hear = |percent, charge, notice| battery.hear(News { reading: Some(Reading { percent, charge }), notice });
        use Charge::{Charging, Discharging, Unknown};
        assert_eq!(hear(21, Discharging, None), None, "it starts");
        assert_eq!(hear(20, Discharging, Some(Notice::Low(20))), Some(Cue::BatteryLow));
        assert_eq!(hear(19, Discharging, Some(Notice::Low(19))), None);
        assert_eq!(hear(19, Discharging, None), None);
        assert_eq!(hear(10, Discharging, Some(Notice::Critical(10))), Some(Cue::BatteryCritical));
        assert_eq!(hear(9, Discharging, Some(Notice::Critical(9))), None);
        assert_eq!(hear(9, Unknown, Some(Notice::Critical(9))), None);
        assert_eq!(hear(9, Charging, None), Some(Cue::ChargerConnected));
        assert_eq!(hear(9, Discharging, Some(Notice::Critical(9))), Some(Cue::ChargerDisconnected), "and nothing else");
        assert_eq!(hear(3, Discharging, Some(Notice::Ending(3, 60))), Some(Cue::BatteryCritical), "once more");
        assert_eq!(hear(3, Discharging, Some(Notice::Ending(3, 59))), None);
        assert_eq!(hear(3, Charging, Some(Notice::Cancelled(3))), Some(Cue::ChargerConnected));
    }

    #[test]
    fn a_device_that_starts_almost_empty_says_so() {
        let reading = Some(Reading { percent: 8, charge: Charge::Discharging });
        assert_eq!(Battery::default().hear(News { reading, notice: Some(Notice::Critical(8)) }), Some(Cue::BatteryCritical));
    }

    /// SoundSetting's samples: battery-low, network-connectivity-established and chime-success.
    #[test]
    fn each_family_plays_one_of_its_own() {
        let samples: Vec<_> = Family::ALL.into_iter().map(|family| (family.sample().family(), family.sample().name())).collect();
        assert_eq!(samples, [(Family::Attention, "battery-low"), (Family::Service, "network-connectivity-established"), (Family::Feedback, "chime-success")]);
    }

    #[test]
    fn every_sound_is_in_the_image() {
        let theme = concat!(env!("CARGO_MANIFEST_DIR"), "/../board/framework13/rootfs-overlay", "/usr/share/sounds/chime/stereo");
        use Cue::*;
        for cue in [
            ChargerConnected, ChargerDisconnected, BatteryLow, BatteryCritical, NetworkThere, NetworkLost, JoinFailed, ServerLost, ServerBack, SignedIn, SignInFailed,
            SessionConnected, SessionDropped,
        ] {
            let file = format!("{theme}/{}.wav", cue.name());
            let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(crate::sound::samples(&bytes).unwrap().len() > 1000, "{file}");
        }
    }
}
