//! Icons from the design system (design/icons, written by tools/import-design-system).
//! Each is drawn in one colour: the SVG's black is replaced by the colour asked for.

use iced::Color;
use iced::widget::{Svg, svg};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Alert,
    ArrowUp,
    BatteryCharging,
    BatteryEmpty,
    BatteryFull,
    BatteryHalf,
    BatteryHigh,
    BatteryLow,
    Check,
    Chevron,
    Close,
    Game,
    Home,
    Key,
    Lock,
    Machine,
    Restart,
    Settings,
    Signout,
    Terminal,
    Wifi1,
    Wifi2,
    Wifi3,
    Wifi4,
    WifiOff,
}

impl Icon {
    fn bytes(self) -> &'static [u8] {
        match self {
            Icon::Alert => include_bytes!("../design/icons/alert.svg"),
            Icon::ArrowUp => include_bytes!("../design/icons/arrow-up.svg"),
            Icon::BatteryCharging => include_bytes!("../design/icons/battery-charging.svg"),
            Icon::BatteryEmpty => include_bytes!("../design/icons/battery-empty.svg"),
            Icon::BatteryFull => include_bytes!("../design/icons/battery-full.svg"),
            Icon::BatteryHalf => include_bytes!("../design/icons/battery-half.svg"),
            Icon::BatteryHigh => include_bytes!("../design/icons/battery-high.svg"),
            Icon::BatteryLow => include_bytes!("../design/icons/battery-low.svg"),
            Icon::Check => include_bytes!("../design/icons/check.svg"),
            Icon::Chevron => include_bytes!("../design/icons/chevron.svg"),
            Icon::Close => include_bytes!("../design/icons/close.svg"),
            Icon::Game => include_bytes!("../design/icons/game.svg"),
            Icon::Home => include_bytes!("../design/icons/home.svg"),
            Icon::Key => include_bytes!("../design/icons/key.svg"),
            Icon::Lock => include_bytes!("../design/icons/lock.svg"),
            Icon::Machine => include_bytes!("../design/icons/machine.svg"),
            Icon::Restart => include_bytes!("../design/icons/restart.svg"),
            Icon::Settings => include_bytes!("../design/icons/settings.svg"),
            Icon::Signout => include_bytes!("../design/icons/signout.svg"),
            Icon::Terminal => include_bytes!("../design/icons/terminal.svg"),
            Icon::Wifi1 => include_bytes!("../design/icons/wifi-1.svg"),
            Icon::Wifi2 => include_bytes!("../design/icons/wifi-2.svg"),
            Icon::Wifi3 => include_bytes!("../design/icons/wifi-3.svg"),
            Icon::Wifi4 => include_bytes!("../design/icons/wifi-4.svg"),
            Icon::WifiOff => include_bytes!("../design/icons/wifi-off.svg"),
        }
    }
}

pub fn icon<'a>(which: Icon, size: f32, color: Color) -> Svg<'a> {
    drawn(which.bytes(), size, color)
}

/// The same for a drawing that the design system doesn't have.
pub fn drawn<'a>(svg: &'static [u8], size: f32, color: Color) -> Svg<'a> {
    iced::widget::svg(svg::Handle::from_memory(svg))
        .width(size)
        .height(size)
        .style(move |_, _| svg::Style { color: Some(color) })
}
