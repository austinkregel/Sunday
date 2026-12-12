//! Home (canvas artboards Home.dc.html and HomeEmpty.dc.html): the session strip and the
//! person's machines.
//!
//! Left out until something backs them: a machine's Terminal, Desktop and Game buttons,
//! and the hints for moving between machines.

use iced::widget::text::Wrapping;
use iced::widget::{column, container, row, scrollable, space};
use iced::{Alignment, Element, Length};
use jiff::Timestamp;

use crate::Message;
use crate::battery::Reading;
use crate::clock::Clock;
use crate::icons::{Icon, icon};
use crate::model::{Control, List, Model};
use crate::server::Machine;
use crate::style::tokens::{radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, kbd, pad, styled};
use crate::topbar;
use crate::widgets::{self, Kind, Mark, TIGHT};

/// The Sessions strip is a four-column grid (F1 to F4).
const SESSION_COLUMNS: usize = 4;
const TILE_MIN_HEIGHT: f32 = 96.0;
const EMPTY_ICON: f32 = 40.0;
const EMPTY_TEXT_MAX: f32 = 520.0;

pub struct View<'a> {
    pub clock: &'a Clock,
    pub clock_label: &'a str,
    pub battery: Option<Reading>,
    pub model: &'a Model,
    /// The machines, once the server has sent them.
    pub list: Option<&'a List>,
    pub now: Timestamp,
}

pub fn view<'a>(v: View<'a>) -> Element<'a, Message> {
    let here = row![kbd("F1", true), styled("Home", ts::LABEL)].spacing(sp::S2).align_y(Alignment::Center);
    column![topbar::view(here.into(), v.clock_label, v.battery, v.model), main(&v)].into()
}

fn main<'a>(v: &View<'a>) -> Element<'a, Message> {
    let p = PALETTE;

    let tile_pad_y = pad(sp::S3);
    let tile = container(row![
        // A zero-width strut holds the tile at its minimum height.
        space().width(0).height(TILE_MIN_HEIGHT - 2.0 * tile_pad_y),
        column![
            row![kbd("F1", true), icon(Icon::Home, topbar::ICON, p.ink), styled("Home", ts::BODY_STRONG)]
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

    let mut content = column![].width(size::CONTENT_MAX);
    if v.model.wifi.no_network() || v.model.outage().is_some() {
        content = content.push(trouble(v)).push(space().height(sp::S6));
    }
    content = content.extend([
        styled("Sessions", ts::HEADING).into(),
        space().height(sp::S3).into(),
        sessions.into(),
        space().height(sp::S8).into(),
        styled("Your machines", ts::HEADING).into(),
        space().height(sp::S3).into(),
        match v.list {
            Some(list) if list.machines.is_empty() => empty(),
            Some(list) => machines(v, list),
            None => waiting(v),
        },
        space().height(sp::S8).into(),
    ]);

    scrollable(
        container(content)
            .padding(iced::Padding { top: sp::S8, ..iced::Padding::ZERO })
            .center_x(Length::Fill),
    )
    .height(Length::Fill)
    .into()
}

/// There is no network, or the server has stopped answering.
fn trouble<'a>(v: &View<'a>) -> Element<'a, Message> {
    let press = |label, control| widgets::push(label, Kind::Secondary, v.model.focus == Some(control), Message::Press(control));
    if v.model.wifi.no_network() {
        let showing = match v.list {
            Some(list) => format!("Showing the list from {}.", v.clock.time(list.at)),
            None => "Sunday needs Wi-Fi to get your machines.".to_owned(),
        };
        let choose = press("Choose a network", Control::ChooseNetwork);
        return widgets::banner(Icon::WifiOff, "No network.".to_owned(), showing, Some(choose));
    }
    let showing = match v.list {
        Some(list) => format!("Showing the list from {}. Sunday keeps trying.", v.clock.time(list.at)),
        None => "Sunday keeps trying.".to_owned(),
    };
    let retry = press("Try now", Control::Retry);
    widgets::banner(Icon::Alert, "Can't reach your machine list.".to_owned(), showing, Some(retry))
}

/// No list yet. Once the banner says why, there is nothing to add.
fn waiting<'a>(v: &View<'a>) -> Element<'a, Message> {
    if v.model.wifi.no_network() || v.model.outage().is_some() {
        space().into()
    } else {
        widgets::working("Getting your machines…")
    }
}

fn empty<'a>() -> Element<'a, Message> {
    let p = PALETTE;
    container(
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
    .style(filled(p.surface, None, radius::LG))
    .into()
}

/// The machine list (MachineRow).
fn machines<'a>(v: &View<'a>, list: &'a List) -> Element<'a, Message> {
    let rows = widgets::list(list.machines.iter().map(|machine| machine_row(v, machine)));
    container(rows).width(Length::Fill).style(filled(PALETTE.surface, None, radius::LG)).into()
}

fn machine_row<'a>(v: &View<'a>, machine: &'a Machine) -> Element<'a, Message> {
    let p = PALETTE;
    let (lead, mark) = if machine.connected { (p.ink, Mark::Online) } else { (p.ink_muted, Mark::Offline) };
    let status = styled(status_words(machine, v.clock, v.now), ts::CAPTION).color(p.ink_muted);
    let text = column![
        styled(machine.name(), ts::BODY_STRONG).wrapping(Wrapping::None),
        row![widgets::mark(mark), status].spacing(TIGHT).align_y(Alignment::Center),
    ]
    .width(Length::Fill)
    .clip(true);
    container(row![icon(Icon::Machine, size::ICON_SIZE, lead), text].spacing(sp::S4).align_y(Alignment::Center))
        .padding([sp::S3, sp::S4])
        .center_y(size::ROW_HEIGHT_TALL)
        .into()
}

/// "Online · macOS", "Offline · Windows · last seen 3 days ago".
fn status_words(machine: &Machine, clock: &Clock, now: Timestamp) -> String {
    let mut words = vec![if machine.connected { "Online" } else { "Offline" }.to_owned()];
    words.extend(system(&machine.platform).map(str::to_owned));
    if !machine.connected {
        words.push(match machine.last_seen() {
            Some(at) => format!("last seen {}", clock.last_seen(at, now)),
            None => "never seen".to_owned(),
        });
    }
    words.join(" · ")
}

/// The system in words. Agents send "darwin" on a Mac, the full product name on Windows
/// ("Microsoft Windows 11 Pro") and the distribution's id on Linux ("ubuntu").
fn system(platform: &str) -> Option<&str> {
    match platform {
        "" => None,
        "darwin" => Some("macOS"),
        p if p.starts_with("Microsoft Windows") => Some("Windows"),
        p => Some(p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_status() {
        let clock = Clock::utc();
        let now: Timestamp = "2026-12-12T15:00:00Z".parse().unwrap();
        for (json, words) in [
            (r#"{"clientId":"a","connected":true,"platform":"darwin","lastPong":0}"#, "Online · macOS"),
            (r#"{"clientId":"a","connected":true,"platform":"Microsoft Windows 11 Pro","lastPong":0}"#, "Online · Windows"),
            (r#"{"clientId":"a","connected":true,"lastPong":0}"#, "Online"),
            (r#"{"clientId":"a","connected":false,"platform":"ubuntu","lastPong":1797084120000}"#, "Offline · ubuntu · last seen 14:02"),
            (r#"{"clientId":"a","connected":false,"lastPong":0}"#, "Offline · never seen"),
        ] {
            let machine: Machine = serde_json::from_str(json).unwrap();
            assert_eq!(status_words(&machine, &clock, now), words);
        }
    }
}
