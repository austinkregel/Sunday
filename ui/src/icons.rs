//! Icons from the design system (design/icons, written by tools/import-design-system).
//! Each is drawn in one colour: the SVG's black is replaced by the colour asked for.

use iced::Color;
use iced::widget::{Svg, svg};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Alert,
    BatteryCharging,
    BatteryEmpty,
    BatteryFull,
    BatteryHalf,
    BatteryHigh,
    BatteryLow,
    Check,
    Home,
    Key,
    Machine,
}

impl Icon {
    fn bytes(self) -> &'static [u8] {
        match self {
            Icon::Alert => include_bytes!("../design/icons/alert.svg"),
            Icon::BatteryCharging => include_bytes!("../design/icons/battery-charging.svg"),
            Icon::BatteryEmpty => include_bytes!("../design/icons/battery-empty.svg"),
            Icon::BatteryFull => include_bytes!("../design/icons/battery-full.svg"),
            Icon::BatteryHalf => include_bytes!("../design/icons/battery-half.svg"),
            Icon::BatteryHigh => include_bytes!("../design/icons/battery-high.svg"),
            Icon::BatteryLow => include_bytes!("../design/icons/battery-low.svg"),
            Icon::Check => include_bytes!("../design/icons/check.svg"),
            Icon::Home => include_bytes!("../design/icons/home.svg"),
            Icon::Key => include_bytes!("../design/icons/key.svg"),
            Icon::Machine => include_bytes!("../design/icons/machine.svg"),
        }
    }
}

pub fn icon<'a>(which: Icon, size: f32, color: Color) -> Svg<'a> {
    svg(svg::Handle::from_memory(which.bytes()))
        .width(size)
        .height(size)
        .style(move |_, _| svg::Style { color: Some(color) })
}
