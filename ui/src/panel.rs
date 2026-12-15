//! The sign-in screen (SignIn, the security key variant): one panel that asks for the
//! email, then for the key. It differs from the design where the project decided so:
//! no PIN step, and an email field the first time (docs/decisions.md). Before it, on an
//! image that names no server, the same panel asks for the server's address (D33).

use iced::widget::{column, container, row, space};
use iced::{Alignment, Element, Length};

use crate::Message;
use crate::battery::News;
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
pub const TITLE: TextStyle = TextStyle { letter_spacing_em: 0.0, ..ts::TITLE_LG };
/// The text of a numbered step starts here (the list's padding in the design).
const STEP_INDENT: f32 = 20.0;

pub struct View<'a> {
    /// None until the person has said which server.
    pub host: Option<&'a str>,
    pub clock: &'a Clock,
    pub clock_label: &'a str,
    pub battery: News,
    pub model: &'a Model,
}

impl View<'_> {
    fn host(&self) -> &str {
        self.host.expect("the server is known before anyone signs in")
    }
}

/// A screen with one thing on it: the bar, the thing, and which keys to use. The thing
/// gets the height that is left, so a long list in it scrolls.
pub fn screen<'a>(v: &View<'a>, content: impl Into<Element<'a, Message>>, hints: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    column![
        topbar::view(styled("Sunday", ts::LABEL).into(), v.clock_label, v.battery, v.model),
        space().height(sp::S16),
        container(container(content).width(size::PANEL_WIDTH)).center_x(Length::Fill).height(Length::Fill),
        space().height(sp::S6),
        container(iced::widget::Row::from_vec(hints).spacing(sp::S6)).center_x(Length::Fill),
        space().height(sp::S8),
    ]
    .into()
}

/// The panel itself.
pub fn panel<'a>(content: iced::widget::Column<'a, Message>, spacing: f32) -> Element<'a, Message> {
    container(content.spacing(spacing).width(Length::Fill))
        .padding(iced::Padding { top: sp::S8, right: sp::S6, bottom: sp::S6, left: sp::S6 })
        .style(filled(PALETTE.surface, None, radius::XL))
        .into()
}

fn sign_in<'a>(v: &View<'a>, content: iced::widget::Column<'a, Message>) -> Element<'a, Message> {
    screen(v, panel(content, sp::S4), vec![widgets::hint("Tab", "Move"), widgets::hint("Enter", "Choose")])
}

pub fn press<'a>(v: &View<'a>, label: &'a str, kind: Kind, control: Control) -> Element<'a, Message> {
    widgets::push(label, kind, v.model.focus == Some(control), Message::Press(control))
}

/// There is no network, which is the first thing to solve.
fn no_network<'a>(v: &View<'a>) -> Option<Element<'a, Message>> {
    v.model.wifi.no_network().then(|| {
        let choose = press(v, "Choose a network", Kind::Secondary, Control::ChooseNetwork);
        let why = "Sunday needs Wi-Fi to sign you in.".to_owned();
        widgets::banner(Icon::WifiOff, "No network.".to_owned(), why, Some(choose))
    })
}

/// The panel's last line: the way out on the left, the way on on the right.
pub fn buttons<'a>(left: Option<Element<'a, Message>>, right: Option<Element<'a, Message>>) -> Element<'a, Message> {
    row![left, space().width(Length::Fill), right].align_y(Alignment::Center).into()
}

fn muted<'a>(words: String) -> Element<'a, Message> {
    styled(words, ts::CAPTION).color(PALETTE.ink_muted).into()
}

pub fn email<'a>(v: View<'a>, typed: &'a str, problem: Option<&'a str>) -> Element<'a, Message> {
    let field = Field {
        id: v.model.field().expect("this screen has one"),
        label: "Email".into(),
        value: typed,
        help: Some("The account your key belongs to. Sunday remembers it on this device."),
        error: problem,
        focused: v.model.focus == Some(Control::Field),
        locked: false,
        secret: None,
    };
    let content = column![
        styled("Sign in", TITLE),
        no_network(&v),
        widgets::field(field, Message::Typed, Message::Press(Control::Continue)),
        muted(format!("Signing in to {}", v.host())),
        buttons(None, Some(press(&v, "Continue", Kind::Primary, Control::Continue))),
    ];
    sign_in(&v, content)
}

/// The image names no server, so the person says which one, once.
pub fn server<'a>(v: View<'a>, typed: &'a str, problem: Option<&'a str>, checking: bool) -> Element<'a, Message> {
    let field = Field {
        id: v.model.field().expect("this screen has one"),
        label: "Server address".into(),
        value: typed,
        help: Some("The compute-agent-server you sign in to, like machines.example.com. Sunday remembers it on this device."),
        error: problem,
        focused: v.model.focus == Some(Control::Field),
        locked: checking,
        secret: None,
    };
    let mut content = column![styled("Which server?", TITLE), no_network(&v), widgets::field(field, Message::Typed, Message::Press(Control::Continue))];
    let go_on = if checking {
        content = content.push(widgets::working(format!("Checking {typed}…")));
        None
    } else {
        Some(press(&v, "Continue", Kind::Primary, Control::Continue))
    };
    sign_in(&v, content.push(buttons(None, go_on)))
}

pub fn key<'a>(v: View<'a>, key: &'a KeyPhase) -> Element<'a, Message> {
    let mut content = column![styled("Sign in with a security key", TITLE)];
    let mut retry = None;

    if let Some(banner) = no_network(&v) {
        content = content.push(banner);
    } else if let Some(reason) = &key.stopped {
        content = content.push(widgets::alert(reason, ts::BODY));
        retry = Some(press(&v, "Try again", Kind::Secondary, Control::Retry));
    } else if let Some(outage) = v.model.outage() {
        let why = match v.model.wifi.network() {
            Some(network) => format!(
                "Sunday is on {}, but the server isn't answering, so it can't check your key yet. Sunday keeps trying.",
                network.name
            ),
            None => "It isn't answering, so Sunday can't check your key yet. Sunday keeps trying.".to_owned(),
        };
        content = content.push(widgets::banner(Icon::Alert, format!("Can't reach {}.", outage.host), why, None));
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
        content = content.push(steps()).push(status(v.host(), key.step));
        if key.unknown_key {
            content = content.push(widgets::alert("That key isn't set up for this account. Try another key.", ts::BODY));
        }
        content = content.push(muted(format!("Signing in to {} as {}", v.host(), key.email)));
    }
    let back = v.model.lock.can_go_back().then(|| press(&v, "Back", Kind::Quiet, Control::Known));
    let change = v.model.can_change_email().then(|| press(&v, "Use a different email", Kind::Quiet, Control::ChangeEmail));
    content = content.push(buttons(Some(row![back, change].into()), retry));
    sign_in(&v, content)
}

/// The device is locked. A key that has signed in here opens it, also without a network.
pub fn locked<'a>(v: View<'a>) -> Element<'a, Message> {
    let key = &v.model.lock.key;
    let mut content = column![styled("Locked", TITLE)];
    let mut retry = None;
    if let Some(alert) = no_guard(&v) {
        content = content.push(alert);
    } else if let Some(reason) = &key.stopped {
        content = content.push(widgets::alert(reason, ts::BODY));
        retry = Some(press(&v, "Try again", Kind::Secondary, Control::Retry));
    } else {
        content = content.push(match key.step {
            None => widgets::working("Looking for your key…"),
            Some(Step::InsertKey) => insert("Insert your security key to unlock."),
            Some(Step::TouchKey) => widgets::working("Touch your key to unlock."),
            Some(Step::Checking) => widgets::working("Unlocking…"),
        });
        if key.unknown_key {
            content = content.push(widgets::alert("That key hasn't been used on this device. Sign in with it, or try another key.", ts::BODY));
        }
    }
    content = content.push(muted(format!("Signed in to {} as {}", v.host(), key.email)));
    let anew = press(&v, "Sign in with another key", Kind::Quiet, Control::Anew);
    content = content.push(buttons(Some(anew), retry));
    sign_in(&v, content)
}

/// Home can't show anything before it knows whether the device is locked.
pub fn starting<'a>(v: View<'a>) -> Element<'a, Message> {
    match no_guard(&v) {
        Some(alert) => screen(&v, panel(column![styled("Sunday can't start", TITLE), alert], sp::S4), Vec::new()),
        None => topbar::view(styled("Sunday", ts::LABEL).into(), v.clock_label, v.battery, v.model),
    }
}

fn no_guard<'a>(v: &View<'a>) -> Option<Element<'a, Message>> {
    v.model.lock.gone_why().map(|why| {
        let why = format!("Without it, Sunday can't tell whether this device is locked: {why}. Sunday keeps trying. Holding the power button switches the device off.");
        widgets::banner(Icon::Alert, "Can't reach the guard.".to_owned(), why, None)
    })
}

fn steps<'a>() -> Element<'a, Message> {
    let step = |number: &'a str, words: &'a str| {
        row![styled(number, ts::BODY).width(STEP_INDENT), styled(words, ts::BODY)]
    };
    column![step("1.", "Insert your security key into a USB port."), step("2.", "Touch the key when it blinks.")]
        .spacing(sp::S1)
        .into()
}

fn insert<'a>(words: &'a str) -> Element<'a, Message> {
    row![icon(Icon::Key, size::ICON_SIZE, PALETTE.accent), styled(words, ts::BODY_STRONG)].spacing(sp::S2).align_y(Alignment::Center).into()
}

fn status<'a>(host: &str, step: Option<Step>) -> Element<'a, Message> {
    match step {
        None => widgets::working(format!("Trying {host}…")),
        Some(Step::InsertKey) => insert("Insert your security key."),
        Some(Step::TouchKey) => widgets::working("Touch your key now."),
        Some(Step::Checking) => widgets::working("Signing in…"),
    }
}
