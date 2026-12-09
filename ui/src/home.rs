//! Home with no machines yet (canvas artboard HomeEmpty.dc.html), with the top bar
//! from the TopBar component.
//!
//! Left out until something backs them: the network item (no Wi-Fi code yet),
//! the Settings button and the "Tab Settings" footer (no Settings page yet).

use iced::font::Weight;
use iced::widget::{column, container, row, space};
use iced::{Alignment, Element, Length};

use crate::Message;
use crate::battery::{Charge, Reading};
use crate::icons::{Icon, icon};
use crate::style::tokens::{radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, kbd, pad, styled, styled_weight};

/// The Sessions strip is a four-column grid (F1 to F4).
const SESSION_COLUMNS: usize = 4;
const TOPBAR_ITEM_HEIGHT: f32 = 28.0;
const TOPBAR_ITEM_GAP: f32 = 6.0;
const TOPBAR_ICON: f32 = 18.0;
const TILE_MIN_HEIGHT: f32 = 96.0;
const EMPTY_ICON: f32 = 40.0;
const EMPTY_TEXT_MAX: f32 = 520.0;

pub struct View<'a> {
    pub clock: &'a str,
    pub battery: Option<Reading>,
}

pub fn view<'a>(v: View<'a>) -> Element<'a, Message> {
    column![top_bar(&v), main()].into()
}

fn top_bar<'a>(v: &View<'a>) -> Element<'a, Message> {
    let here = row![kbd("F1", true), styled("Home", ts::LABEL)]
        .spacing(sp::S2)
        .align_y(Alignment::Center);
    let mut bar = row![here, space().width(Length::Fill)]
        .spacing(sp::S4)
        .align_y(Alignment::Center);
    if let Some(reading) = v.battery {
        bar = bar.push(battery_item(reading));
    }
    bar = bar.push(item(None, styled_weight(v.clock, ts::CAPTION, Weight::Semibold)));
    container(bar)
        .height(size::TOPBAR_HEIGHT)
        .padding([0.0, sp::S4])
        .center_y(size::TOPBAR_HEIGHT)
        .width(Length::Fill)
        .into()
}

/// A top bar item: optional icon and a label, 28 high.
fn item<'a>(glyph: Option<iced::widget::Svg<'a>>, label: iced::widget::Text<'a>) -> Element<'a, Message> {
    let mut r = row![].spacing(TOPBAR_ITEM_GAP).align_y(Alignment::Center);
    if let Some(g) = glyph {
        r = r.push(g);
    }
    container(r.push(label))
        .height(TOPBAR_ITEM_HEIGHT)
        .padding([0.0, sp::S2])
        .center_y(TOPBAR_ITEM_HEIGHT)
        .into()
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

/// The battery item's icon, label and whether it takes the critical style.
fn battery_state(r: Reading) -> (Icon, String, bool) {
    let p = r.percent;
    // `critical` is the TopBar's low style: status-error colour at weight 600.
    // At 3% and below the design shows "Shutting down" with a countdown; nothing
    // shuts the device down yet, so that state is not shown.
    match r.charge {
        Charge::Charging => (Icon::BatteryCharging, format!("{p}% · Charging"), false),
        Charge::Full => (Icon::BatteryCharging, format!("{p}% · Charged"), false),
        // The TopBar preview's "Battery 82%, not charging" shows the level alone.
        Charge::NotCharging => (level_icon(p), format!("{p}%"), false),
        Charge::Discharging => match p {
            0..=10 => (Icon::BatteryEmpty, format!("{p}% · Almost empty, plug in now"), true),
            11..=20 => (Icon::BatteryLow, format!("{p}% · Low"), false),
            _ => (level_icon(p), format!("{p}%"), false),
        },
    }
}

fn battery_item<'a>(r: Reading) -> Element<'a, Message> {
    let (glyph, label, critical) = battery_state(r);
    let color = if critical { PALETTE.status_error } else { PALETTE.ink };
    let weight = if critical { Weight::Semibold } else { ts::CAPTION.weight };
    item(
        Some(icon(glyph, TOPBAR_ICON, color)),
        styled_weight(label, ts::CAPTION, weight).color(color),
    )
}

fn main<'a>() -> Element<'a, Message> {
    let p = PALETTE;

    let tile_pad_y = pad(sp::S3);
    let tile = container(row![
        // A zero-width strut holds the tile at its minimum height.
        space().width(0).height(TILE_MIN_HEIGHT - 2.0 * tile_pad_y),
        column![
            row![kbd("F1", true), icon(Icon::Home, TOPBAR_ICON, p.ink), styled("Home", ts::BODY_STRONG)]
                .spacing(sp::S2)
                .align_y(Alignment::Center),
            styled("Showing", ts::CAPTION).color(p.ink_muted),
            styled("No other sessions yet", ts::CAPTION).color(p.ink_muted),
        ]
        .spacing(sp::S2),
    ])
    .padding([tile_pad_y, pad(sp::S4)])
    .width(Length::Fill)
    .style(filled(p.surface_selected, Some(p.accent), radius::LG));

    let mut sessions = row![tile].spacing(sp::S6);
    for _ in 1..SESSION_COLUMNS {
        sessions = sessions.push(space().width(Length::Fill));
    }

    let empty = container(
        column![
            icon(Icon::Machine, EMPTY_ICON, p.ink_muted),
            styled("No machines yet", ts::TITLE),
            container(
                styled("Machines appear here once their agent is installed and signed in to your account.", ts::BODY)
                    .color(p.ink_muted)
                    .align_x(Alignment::Center),
            )
            .max_width(EMPTY_TEXT_MAX),
        ]
        .spacing(sp::S3)
        .align_x(Alignment::Center),
    )
    .padding([sp::S16, sp::S8])
    .center_x(Length::Fill)
    .style(filled(p.surface, None, radius::LG));

    let content = column![
        styled("Sessions", ts::HEADING),
        space().height(sp::S3),
        sessions,
        space().height(sp::S8),
        styled("Your machines", ts::HEADING),
        space().height(sp::S3),
        empty,
    ]
    .width(size::CONTENT_MAX);

    container(content)
        .padding(iced::Padding { top: sp::S8, ..iced::Padding::ZERO })
        .center_x(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(percent: u8, charge: Charge) -> (Icon, String, bool) {
        battery_state(Reading { percent, charge })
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
    }

    #[test]
    fn on_the_charger() {
        assert_eq!(state(64, Charge::Charging), (Icon::BatteryCharging, "64% · Charging".to_owned(), false));
        assert_eq!(state(100, Charge::Full), (Icon::BatteryCharging, "100% · Charged".to_owned(), false));
        assert_eq!(state(82, Charge::NotCharging), (Icon::BatteryHigh, "82%".to_owned(), false));
        assert_eq!(state(9, Charge::NotCharging), (Icon::BatteryEmpty, "9%".to_owned(), false));
    }
}
