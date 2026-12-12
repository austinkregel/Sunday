//! The Wi-Fi screens (canvas artboards Main.dc.html and WiFiJoin.dc.html): choose a
//! network, then its password. "Other network…" leads to a panel for the name first,
//! which has no artboard; it is made like the one for the password.

use iced::widget::text::Wrapping;
use iced::widget::{column, container, row, space};
use iced::{Alignment, Element, Length};

use crate::Message;
use crate::icons::{Icon, icon};
use crate::join::{Entry, Row, Wifi, can_join};
use crate::model::Control;
use crate::panel::{self, TITLE, View, press};
use crate::style::tokens::{radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, styled};
use crate::topbar::signal_icon;
use crate::widgets::{self, Field, Kind, Mark, SMALL_ICON, Secret, TIGHT};
use crate::wifi::{Link, Network, Security, Signal, Target};

pub const LIST: &str = "networks";
/// The alert beside a row's sub-line is smaller than elsewhere.
const ROW_ALERT: f32 = 14.0;

/// "Choose a Wi-Fi network".
pub fn list<'a>(v: View<'a>) -> Element<'a, Message> {
    let wifi = &v.model.wifi;
    let close = wifi.can_close().then(|| press(&v, "Close", Kind::Quiet, Control::Close));
    let title = column![
        row![styled("Choose a Wi-Fi network", TITLE), space().width(Length::Fill), close].align_y(Alignment::Center),
        styled("Sunday needs it to reach your machines.", ts::BODY).color(PALETTE.ink_muted),
    ]
    .spacing(sp::S2);
    let body: Element<'a, Message> = match wifi.unavailable() {
        Some(why) => widgets::alert(why, ts::BODY),
        None => container(widgets::scrolling(LIST, rows(&v))).style(filled(PALETTE.surface, None, radius::LG)).into(),
    };
    let mut hints = Vec::new();
    if wifi.unavailable().is_none() {
        hints.push(row![widgets::hint("↑", ""), widgets::hint("↓", "Move")].into());
        hints.push(widgets::hint("Enter", "Join"));
    }
    if wifi.can_close() {
        hints.push(widgets::hint("Esc", "Close"));
    }
    panel::screen(&v, column![title, body].spacing(sp::S6), hints)
}

fn rows<'a>(v: &View<'a>) -> Element<'a, Message> {
    let wifi = &v.model.wifi;
    let networks = wifi.networks();
    // "Other network…" comes last. Before the first network is found, a line says that
    // Sunday is looking.
    let looking = networks.is_empty();
    let count = networks.len() + usize::from(looking) + 1;
    let focused = |row: &Row| v.model.focus == Some(Control::Networks) && wifi.selected() == Some(row);

    let mut rows: Vec<Element<'a, Message>> = Vec::new();
    if looking {
        let line = container(widgets::working("Looking for networks…")).padding([0.0, sp::S4]).center_y(size::ROW_HEIGHT_TALL);
        rows.push(line.into());
    }
    for (at, network) in networks.iter().enumerate() {
        let row = Row::Listed(network.id.clone());
        let focused = focused(&row);
        let choose = can_join(network).then_some(Message::Choose(row));
        let corners = widgets::row_corners(at, count);
        rows.push(widgets::list_row(network_row(wifi, network), size::ROW_HEIGHT_TALL, corners, focused, choose));
    }
    // Its title lines up with the names above it.
    let other = row![space().width(size::ICON_SIZE), styled("Other network…", ts::BODY_STRONG).color(PALETTE.accent)].spacing(sp::S4);
    let corners = widgets::row_corners(count - 1, count);
    rows.push(widgets::list_row(other, size::ROW_HEIGHT, corners, focused(&Row::Other), Some(Message::Choose(Row::Other))));
    widgets::list(rows)
}

fn network_row<'a>(wifi: &'a Wifi, network: &'a Network) -> Element<'a, Message> {
    let p = PALETTE;
    let ink = if can_join(network) { p.ink } else { p.ink_disabled };
    let text = column![
        styled(network.name.as_str(), ts::BODY_STRONG).color(ink).wrapping(Wrapping::None),
        sub_line(wifi, network),
    ]
    .width(Length::Fill)
    .clip(true);
    let lock = (network.security != Security::Open).then(|| icon(Icon::Lock, SMALL_ICON, p.ink_muted));
    row![icon(signal_icon(network.signal), size::ICON_SIZE, ink), text, lock].spacing(sp::S4).align_y(Alignment::Center).into()
}

/// What is going on with the network, or else its security and signal.
fn sub_line<'a>(wifi: &'a Wifi, network: &'a Network) -> Element<'a, Message> {
    let p = PALETTE;
    let muted = |words: String| styled(words, ts::CAPTION).color(p.ink_muted);
    let joining = network.link == Link::Connecting || matches!(wifi.joining_target(), Some(Target::Listed(id)) if *id == network.id);
    let line = if joining {
        row![widgets::mark(Mark::Connecting), muted("Joining…".to_owned())]
    } else if let Some(why) = wifi.failure(network) {
        row![icon(Icon::Alert, ROW_ALERT, p.status_error), styled(why, ts::CAPTION).color(p.status_error)]
    } else if network.link == Link::Online {
        row![icon(Icon::Check, SMALL_ICON, p.accent), muted(format!("Connected · {}", about(network)))]
    } else {
        row![muted(about(network))]
    };
    line.spacing(TIGHT).align_y(Alignment::Center).into()
}

/// "Secured · Good signal".
fn about(network: &Network) -> String {
    let security = match network.security {
        Security::Open => "Open network: anyone nearby can see what you send",
        Security::Password => "Secured",
        Security::Enterprise => return "Needs a personal account, which Sunday can't use yet".to_owned(),
        Security::Wep => return "Uses WEP, which Sunday can't join".to_owned(),
    };
    let signal = match network.signal {
        Signal::Weak => "Weak signal",
        Signal::Fair => "Fair signal",
        Signal::Good => "Good signal",
        Signal::Strong => "Strong signal",
    };
    format!("{security} · {signal}")
}

/// The panel that asks for something: what it is about, the field, and its buttons.
fn ask<'a>(v: &View<'a>, glyph: Icon, title: String, about: String, field: Field<'a, Message>, next: &'a str, doing: String) -> Element<'a, Message> {
    let joining = v.model.wifi.joining();
    let heading = row![
        icon(glyph, size::ICON_SIZE, PALETTE.ink),
        column![styled(title, ts::TITLE), styled(about, ts::CAPTION).color(PALETTE.ink_muted)],
    ]
    .spacing(sp::S4)
    .align_y(Alignment::Center);
    let cancel = press(v, "Cancel", Kind::Secondary, Control::Cancel);
    let buttons = if joining {
        panel::buttons(Some(widgets::working(doing)), Some(cancel))
    } else {
        panel::buttons(None, Some(row![cancel, press(v, next, Kind::Primary, Control::Continue)].spacing(sp::S3).into()))
    };
    let content = column![heading, widgets::field(field, Message::Typed, Message::Press(Control::Continue)), buttons];
    let mut hints = Vec::new();
    if !joining {
        hints.push(widgets::hint("Enter", next));
    }
    hints.push(widgets::hint("Esc", "Back to networks"));
    panel::screen(v, panel::panel(content, sp::S6), hints)
}

pub fn password<'a>(v: View<'a>, entry: &'a Entry, caps_lock: bool) -> Element<'a, Message> {
    let network = v.model.wifi.networks().iter().find(|n| Target::Listed(n.id.clone()) == entry.target);
    let (glyph, about) = match (network, &entry.target) {
        (Some(network), _) => (signal_icon(network.signal), about(network)),
        (None, Target::Hidden(_)) => (Icon::Lock, "Secured · Hidden network".to_owned()),
        (None, Target::Listed(_)) => (Icon::WifiOff, "Out of range now".to_owned()),
    };
    let field = Field {
        id: v.model.field().expect("this screen has one"),
        label: format!("Password for {}", entry.name).into(),
        value: &entry.typed.0,
        help: None,
        error: entry.problem.as_deref(),
        focused: v.model.focus == Some(Control::Field),
        locked: v.model.wifi.joining(),
        secret: Some(Secret {
            shown: entry.shown,
            focused: v.model.focus == Some(Control::Show),
            toggle: Message::Press(Control::Show),
            caps_lock,
        }),
    };
    ask(&v, glyph, format!("Join {}", entry.name), about, field, "Join", "Joining…".to_owned())
}

pub fn name<'a>(v: View<'a>, typed: &'a str, problem: Option<&'a str>) -> Element<'a, Message> {
    let field = Field {
        id: v.model.field().expect("this screen has one"),
        label: "Network name".into(),
        value: typed,
        help: Some("Exactly as it's written on the router, capitals included."),
        error: problem,
        focused: v.model.focus == Some(Control::Field),
        locked: v.model.wifi.joining(),
        secret: None,
    };
    let about = "For a network that doesn't show its name".to_owned();
    ask(&v, Icon::Wifi4, "Join another network".to_owned(), about, field, "Continue", format!("Looking for {typed}…"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::join::tests::network;

    #[test]
    fn says_what_a_network_is() {
        for (security, words) in [
            (Security::Password, "Secured · Good signal"),
            (Security::Open, "Open network: anyone nearby can see what you send · Good signal"),
            (Security::Enterprise, "Needs a personal account, which Sunday can't use yet"),
            (Security::Wep, "Uses WEP, which Sunday can't join"),
        ] {
            assert_eq!(about(&network("Bramble", security)), words);
        }
    }
}
