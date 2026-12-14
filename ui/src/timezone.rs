//! The screen that asks for the time zone. The clock in the top bar opens it. The design has
//! none, so it is made like the list of networks.

use iced::widget::{column, container, row, space};
use iced::{Alignment, Element, Length};

use crate::Message;
use crate::clock::Clock;
use crate::model::Control;
use crate::panel::{self, TITLE, View, press};
use crate::style::tokens::{radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, styled};
use crate::widgets::{self, Field, Kind};
use crate::zones::{Ask, Zone};

pub fn view<'a>(v: View<'a>, ask: &'a Ask, now: jiff::Timestamp) -> Element<'a, Message> {
    let muted = |words: String| styled(words, ts::BODY).color(PALETTE.ink_muted);
    let title = column![
        row![styled("Choose a time zone", TITLE), space().width(Length::Fill), press(&v, "Close", Kind::Quiet, Control::Close)].align_y(Alignment::Center),
        muted(format!("The clock shows {} now.", v.clock.place())),
    ]
    .spacing(sp::S2);
    let (found, more) = v.model.zones.found();
    let problem = match &ask.problem {
        None if found.is_empty() && !ask.typed.trim().is_empty() => Some("No place by that name. Try the country, or a bigger city near you."),
        problem => problem.as_deref(),
    };
    let field = Field {
        id: v.model.field().expect("this screen has one"),
        label: "City or country".into(),
        value: &ask.typed,
        help: Some("The biggest city near you, or your country."),
        error: problem,
        focused: v.model.focus == Some(Control::Field),
        locked: false,
        secret: None,
    };
    let enter = v.model.zones.selected().map_or(Message::Press(Control::Field), Message::Zone);
    let mut content = column![title, widgets::field(field, Message::Typed, enter)].spacing(sp::S4);
    if !found.is_empty() {
        let count = found.len();
        let rows = found.into_iter().enumerate().map(|(at, zone)| {
            let corners = widgets::row_corners(at, count);
            widgets::row_button(inside(zone, now), size::ROW_HEIGHT, sp::S4, corners, at == ask.at, false, Some(Message::Zone(zone.name.clone())))
        });
        content = content.push(container(widgets::list(rows)).style(filled(PALETTE.surface, None, radius::LG)));
    }
    if more > 0 {
        content = content.push(muted(format!("And {more} more. Type a little more to find yours.")));
    }
    let hints = vec![row![widgets::hint("↑", ""), widgets::hint("↓", "Move")].into(), widgets::hint("Enter", "Choose"), widgets::hint("Esc", "Close")];
    panel::screen(&v, content, hints)
}

/// The place, what it is about, and the time there.
fn inside<'a>(zone: &Zone, now: jiff::Timestamp) -> Element<'a, Message> {
    let time = Clock::of(&zone.name).map(|clock| styled(clock.time(now), ts::BODY)).ok();
    let about = container(styled(zone.about.clone(), ts::CAPTION).color(PALETTE.ink_muted).wrapping(iced::widget::text::Wrapping::None));
    row![styled(zone.place.clone(), ts::BODY_STRONG), about.width(Length::Fill).clip(true), time].spacing(sp::S3).align_y(Alignment::Center).into()
}
