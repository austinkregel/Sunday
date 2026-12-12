//! The sign-in screen (SignIn, the security key variant): one panel that asks for the
//! email, then for the key. It differs from the design where the project decided so:
//! no PIN step, and an email field the first time (docs/decisions.md).

use iced::widget::{column, container, row, space};
use iced::{Alignment, Element, Length};

use crate::Message;
use crate::battery::Reading;
use crate::clock::Clock;
use crate::icons::{Icon, icon};
use crate::model::{Control, KeyPhase, Model};
use crate::signin::Step;
use crate::style::tokens::{TextStyle, radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, styled};
use crate::topbar;
use crate::widgets::{self, Field, Kind, TIGHT};

/// The design tightens this one title by 0.01 em, 0.28 of a pixel per letter, which the
/// text renderer can't do.
const TITLE: TextStyle = TextStyle { letter_spacing_em: 0.0, ..ts::TITLE_LG };
/// The text of a numbered step starts here (the list's padding in the design).
const STEP_INDENT: f32 = 20.0;

pub const EMAIL_FIELD: &str = "email";

pub struct View<'a> {
    pub host: &'a str,
    pub clock: &'a Clock,
    pub clock_label: &'a str,
    pub battery: Option<Reading>,
    pub model: &'a Model,
}

/// The screen around a panel's content.
fn screen<'a>(v: &View<'a>, content: iced::widget::Column<'a, Message>) -> Element<'a, Message> {
    let panel = container(content.spacing(sp::S4).width(Length::Fill))
        .width(size::PANEL_WIDTH)
        .padding(iced::Padding { top: sp::S8, right: sp::S6, bottom: sp::S6, left: sp::S6 })
        .style(filled(PALETTE.surface, None, radius::XL));
    let hints = row![widgets::hint("Tab", "Move"), widgets::hint("Enter", "Choose")].spacing(sp::S6);
    column![
        topbar::view(styled("Sunday", ts::LABEL).into(), v.clock_label, v.battery),
        space().height(sp::S16),
        container(panel).center_x(Length::Fill),
        space().height(Length::Fill),
        container(hints).center_x(Length::Fill),
        space().height(sp::S8),
    ]
    .into()
}

fn press<'a>(v: &View<'a>, label: &'a str, kind: Kind, control: Control) -> Element<'a, Message> {
    widgets::push(label, kind, v.model.focus == Some(control), Message::Press(control))
}

/// The panel's last line: the way out on the left, the way on on the right.
fn buttons<'a>(left: Option<Element<'a, Message>>, right: Option<Element<'a, Message>>) -> Element<'a, Message> {
    row![left, space().width(Length::Fill), right].align_y(Alignment::Center).into()
}

fn muted<'a>(words: String) -> Element<'a, Message> {
    styled(words, ts::CAPTION).color(PALETTE.ink_muted).into()
}

pub fn email<'a>(v: View<'a>, typed: &'a str, problem: Option<&'a str>) -> Element<'a, Message> {
    let field = Field {
        id: EMAIL_FIELD,
        label: "Email",
        value: typed,
        help: "The account your key belongs to. Sunday remembers it on this device.",
        error: problem,
        focused: v.model.focus == Some(Control::EmailField),
    };
    let content = column![
        styled("Sign in", TITLE),
        widgets::field(field, Message::Typed, Message::Press(Control::Continue)),
        muted(format!("Signing in to {}", v.host)),
        buttons(None, Some(press(&v, "Continue", Kind::Primary, Control::Continue))),
    ];
    screen(&v, content)
}

pub fn key<'a>(v: View<'a>, key: &'a KeyPhase) -> Element<'a, Message> {
    let mut content = column![styled("Sign in with a security key", TITLE)];
    let mut retry = None;

    if let Some(reason) = &key.stopped {
        content = content.push(widgets::alert(reason, ts::BODY));
        retry = Some(press(&v, "Try again", Kind::Secondary, Control::Retry));
    } else if let Some(outage) = v.model.outage() {
        content = content.push(widgets::banner(
            format!("Can't reach {}.", outage.host),
            "It isn't answering, so Sunday can't check your key yet. Sunday keeps trying.".to_owned(),
            None,
        ));
        if v.model.trying {
            content = content.push(widgets::working(format!("Trying {}…", outage.host)));
        } else {
            content = content.push(muted(format!("Last tried {} · {}", v.clock.time(outage.last_tried), outage.reason)));
            retry = Some(press(&v, "Try now", Kind::Primary, Control::Retry));
        }
    } else {
        if let Some(host) = &v.model.recovered {
            let words = styled(format!("{host} is answering again."), ts::BODY);
            let line = row![icon(Icon::Check, size::ICON_SIZE, PALETTE.accent), words];
            content = content.push(line.spacing(TIGHT).align_y(Alignment::Center));
        }
        content = content.push(steps()).push(status(v.host, key.step));
        if key.unknown_key {
            content = content.push(widgets::alert("That key isn't set up for this account. Try another key.", ts::BODY));
        }
        content = content.push(muted(format!("Signing in to {} as {}", v.host, key.email)));
    }
    let change = press(&v, "Use a different email", Kind::Quiet, Control::ChangeEmail);
    content = content.push(buttons(Some(change), retry));
    screen(&v, content)
}

fn steps<'a>() -> Element<'a, Message> {
    let step = |number: &'a str, words: &'a str| {
        row![styled(number, ts::BODY).width(STEP_INDENT), styled(words, ts::BODY)]
    };
    column![step("1.", "Insert your security key into a USB port."), step("2.", "Touch the key when it blinks.")]
        .spacing(sp::S1)
        .into()
}

fn status<'a>(host: &str, step: Option<Step>) -> Element<'a, Message> {
    match step {
        None => widgets::working(format!("Trying {host}…")),
        Some(Step::InsertKey) => {
            row![icon(Icon::Key, size::ICON_SIZE, PALETTE.accent), styled("Insert your security key.", ts::BODY_STRONG)]
                .spacing(sp::S2)
                .align_y(Alignment::Center)
                .into()
        }
        Some(Step::TouchKey) => widgets::working("Touch your key now."),
        Some(Step::Checking) => widgets::working("Signing in…"),
    }
}
