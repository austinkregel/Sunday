//! The top bar every screen starts with (the TopBar component).

use iced::font::Weight;
use iced::widget::{button, container, row, space};
use iced::{Alignment, Border, Element, Length};

use crate::Message;
use crate::battery::{Charge, News, Notice, Reading};
use crate::icons::{Icon, drawn, icon};
use crate::join::Wifi;
use crate::model::{Control, Model};
use crate::power;
use crate::style::tokens::{radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, styled, styled_weight};
use crate::widgets::focus_ring;
use crate::wifi::Signal;

const ITEM_HEIGHT: f32 = 28.0;
const ITEM_GAP: f32 = 6.0;
pub const ICON: f32 = 18.0;

/// The bar: what is showing on the left; the network, the battery, the clock, Settings and the
/// power menu on the right.
pub fn view<'a>(here: Element<'a, Message>, clock: &'a str, battery: News, model: &'a Model) -> Element<'a, Message> {
    let mut bar = row![here, space().width(Length::Fill)]
        .spacing(sp::S4)
        .align_y(Alignment::Center);
    if model.wifi.known() && model.lock.is_known() {
        bar = bar.push(network_item(model));
    }
    if let Some(reading) = battery.reading {
        bar = bar.push(battery_item(reading, matches!(battery.notice, Some(Notice::Ending(..)))));
    }
    bar = bar.push(pressed(styled_weight(clock, ts::CAPTION, Weight::Semibold), model.zones.ask.is_some(), model, Control::Clock));
    if model.signed_in() {
        bar = bar.push(settings_item(model));
    }
    if model.lock.is_known() {
        bar = bar.push(power_item(model));
    }
    container(bar)
        .height(size::TOPBAR_HEIGHT)
        .padding([0.0, sp::S4])
        .center_y(size::TOPBAR_HEIGHT)
        .width(Length::Fill)
        .into()
}

/// What is in a top bar item: an optional icon and a label.
fn inside<'a>(glyph: Option<iced::widget::Svg<'a>>, label: iced::widget::Text<'a>) -> iced::widget::Row<'a, Message> {
    let mut r = row![].spacing(ITEM_GAP).align_y(Alignment::Center);
    if let Some(g) = glyph {
        r = r.push(g);
    }
    r.push(label)
}

/// A top bar item, 28 high.
fn item<'a>(glyph: Option<iced::widget::Svg<'a>>, label: iced::widget::Text<'a>) -> Element<'a, Message> {
    container(inside(glyph, label))
        .height(ITEM_HEIGHT)
        .padding([0.0, sp::S2])
        .center_y(ITEM_HEIGHT)
        .into()
}

/// The fan for a signal: as many arcs as there are steps above weak.
pub fn signal_icon(signal: Signal) -> Icon {
    match signal {
        Signal::Weak => Icon::Wifi1,
        Signal::Fair => Icon::Wifi2,
        Signal::Good => Icon::Wifi3,
        Signal::Strong => Icon::Wifi4,
    }
}

/// The network item's icon and label. The design has no word or icon for a cable yet.
pub fn network_state(wifi: &Wifi) -> (Option<Icon>, &str) {
    match wifi.network() {
        Some(network) => (Some(signal_icon(network.signal)), &network.name),
        None if wifi.cable() => (None, "Wired network"),
        None => (Some(Icon::WifiOff), "No network"),
    }
}

/// The network, which opens the list of networks. While that is showing, the item has
/// the fill of the page you are on and does nothing.
fn network_item(model: &Model) -> Element<'_, Message> {
    let (glyph, label) = network_state(&model.wifi);
    let here = model.wifi.screen().is_some();
    pressed(inside(glyph.map(|g| icon(g, ICON, PALETTE.ink)), styled(label, ts::CAPTION)), here, model, Control::Network)
}

/// Opens Settings. While they are showing, it has their fill and does nothing.
fn settings_item(model: &Model) -> Element<'_, Message> {
    let inside = inside(Some(icon(Icon::Settings, ICON, PALETTE.ink)), styled("Settings", ts::CAPTION));
    pressed(inside, model.shown_settings().is_some(), model, Control::Settings)
}

/// Opens the power menu.
fn power_item(model: &Model) -> Element<'_, Message> {
    pressed(drawn(power::POWER, ICON, PALETTE.ink), model.lock.menu.is_some(), model, Control::Power)
}

/// An item that opens something, and has a fill while that is `here`. Where it can't, it only
/// shows what it shows.
fn pressed<'a>(inside: impl Into<Element<'a, Message>>, here: bool, model: &Model, opens: Control) -> Element<'a, Message> {
    let can = !here && model.controls().contains(&opens);
    let control = button(container(inside).center_y(Length::Fill))
        .height(ITEM_HEIGHT)
        .padding([0.0, sp::S2])
        .style(move |_, status| {
            let background = match status {
                _ if here => Some(PALETTE.surface_selected),
                button::Status::Hovered | button::Status::Pressed => Some(PALETTE.surface_hover),
                button::Status::Active | button::Status::Disabled => None,
            };
            button::Style {
                background: background.map(Into::into),
                text_color: PALETTE.ink,
                border: Border { radius: radius::MD.into(), ..Border::default() },
                ..button::Style::default()
            }
        })
        .on_press_maybe(can.then_some(Message::Press(opens)));
    focus_ring(control, radius::MD, model.focus == Some(opens))
}

/// Icon for a level, from the TopBar steps.
fn level_icon(percent: u8) -> Icon {
    match percent {
        90..=100 => Icon::BatteryFull,
        60..=89 => Icon::BatteryHigh,
        21..=59 => Icon::BatteryHalf,
        11..=20 => Icon::BatteryLow,
        0..=10 => Icon::BatteryEmpty,
        _ => unreachable!("battery::read rejects capacities above 100"),
    }
}

/// The battery item's icon, label and whether it takes the critical style. At the end, the
/// device is about to switch off.
fn battery_state(r: Reading, ending: bool) -> (Icon, String, bool) {
    let p = r.percent;
    // `critical` is the TopBar's low style: status-error colour at weight 600.
    if ending {
        return (Icon::BatteryEmpty, format!("{p}% · Shutting down"), true);
    }
    match r.charge {
        Charge::Charging => (Icon::BatteryCharging, format!("{p}% · Charging"), false),
        Charge::Full => (Icon::BatteryCharging, format!("{p}% · Charged"), false),
        // The TopBar preview's "Battery 82%, not charging" shows the level alone.
        Charge::NotCharging | Charge::Unknown => (level_icon(p), format!("{p}%"), false),
        Charge::Discharging => match p {
            0..=10 => (Icon::BatteryEmpty, format!("{p}% · Almost empty, plug in now"), true),
            11..=20 => (Icon::BatteryLow, format!("{p}% · Low"), false),
            _ => (level_icon(p), format!("{p}%"), false),
        },
    }
}

fn battery_item<'a>(r: Reading, ending: bool) -> Element<'a, Message> {
    let (glyph, label, critical) = battery_state(r, ending);
    let color = if critical { PALETTE.status_error } else { PALETTE.ink };
    let weight = if critical { Weight::Semibold } else { ts::CAPTION.weight };
    item(
        Some(icon(glyph, ICON, color)),
        styled_weight(label, ts::CAPTION, weight).color(color),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(percent: u8, charge: Charge) -> (Icon, String, bool) {
        battery_state(Reading { percent, charge }, false)
    }

    /// The TopBar component's level steps and labels, on battery.
    #[test]
    fn discharging_steps() {
        use Icon::*;
        for (p, icon, label, critical) in [
            (100, BatteryFull, "100%", false),
            (96, BatteryFull, "96%", false),
            (90, BatteryFull, "90%", false),
            (89, BatteryHigh, "89%", false),
            (82, BatteryHigh, "82%", false),
            (60, BatteryHigh, "60%", false),
            (59, BatteryHalf, "59%", false),
            (41, BatteryHalf, "41%", false),
            (21, BatteryHalf, "21%", false),
            (20, BatteryLow, "20% · Low", false),
            (18, BatteryLow, "18% · Low", false),
            (11, BatteryLow, "11% · Low", false),
            (10, BatteryEmpty, "10% · Almost empty, plug in now", true),
            (9, BatteryEmpty, "9% · Almost empty, plug in now", true),
            (3, BatteryEmpty, "3% · Almost empty, plug in now", true),
            (0, BatteryEmpty, "0% · Almost empty, plug in now", true),
        ] {
            assert_eq!(state(p, Charge::Discharging), (icon, label.to_owned(), critical), "{p}%");
        }
        let empty = Reading { percent: 3, charge: Charge::Discharging };
        assert_eq!(battery_state(empty, true), (BatteryEmpty, "3% · Shutting down".to_owned(), true));
    }

    #[test]
    fn on_the_charger() {
        assert_eq!(state(64, Charge::Charging), (Icon::BatteryCharging, "64% · Charging".to_owned(), false));
        assert_eq!(state(100, Charge::Full), (Icon::BatteryCharging, "100% · Charged".to_owned(), false));
        assert_eq!(state(82, Charge::NotCharging), (Icon::BatteryHigh, "82%".to_owned(), false));
        assert_eq!(state(9, Charge::NotCharging), (Icon::BatteryEmpty, "9%".to_owned(), false));
    }
}
