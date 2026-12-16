//! Home (canvas artboards Home.dc.html, HomeEmpty.dc.html, Sessions.dc.html and
//! SessionPicker.dc.html): the strip of sessions, the person's machines, and what opens over
//! them.
//!
//! Left out until something backs it: the Desktop session.

use iced::widget::text::Wrapping;
use iced::widget::{Svg, button, column, container, row, scrollable, space};
use iced::{Alignment, Border, Element, Length};
use jiff::Timestamp;

use crate::Message;
use crate::battery::{self, News, Notice};
use crate::clock::Clock;
use crate::desk::{COLUMNS, Game, OnMachine, RowButton, Sheet, Stop, Tile};
use crate::icons::{Icon, drawn, icon};
use crate::model::{self, Control, List, Model, Press};
use crate::server::Machine;
use crate::session::{self, Open, SLOTS, State};
use crate::style::tokens::{radius, shadow, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, floating, kbd, pad, spaced, styled};
use crate::topbar;
use crate::widgets::{self, Field, Kind, Mark, TIGHT};

/// The part that scrolls, if there are many machines.
pub const CONTENT: &str = "home";
const TILE_MIN_HEIGHT: f32 = 96.0;
const TILE_ALERT: f32 = 14.0;
/// The design system has none for it yet. This is in its style.
const REBASE: &[u8] = include_bytes!("../icons/rebase.svg");
const EMPTY_ICON: f32 = 40.0;
const EMPTY_TEXT_MAX: f32 = 520.0;
/// The picker, and a session type in it.
const PICKER_WIDTH: f32 = 420.0;
const CHOICE_HEIGHT: f32 = 64.0;

pub struct View<'a> {
    pub clock: &'a Clock,
    pub clock_label: &'a str,
    pub battery: News,
    pub model: &'a Model,
    /// The machines, once the server has sent them.
    pub list: Option<&'a List>,
    pub now: Timestamp,
}

/// Where the top bar says you are, on Home and on Settings.
pub fn here<'a>(model: &Model) -> Element<'a, Message> {
    row![kbd("F1", true), styled("Home", ts::LABEL), running(model.desk.running())].spacing(sp::S2).align_y(Alignment::Center).into()
}

pub fn view<'a>(v: View<'a>) -> Element<'a, Message> {
    let home = column![
        topbar::view(here(v.model), v.clock_label, v.battery, v.model),
        main(&v),
        space().height(sp::S6),
        container(iced::widget::Row::from_vec(hints(v.model)).spacing(sp::S6)).center_x(Length::Fill),
        space().height(sp::S8),
    ]
    .into();
    match v.model.sheet() {
        Some(Sheet::End(slot)) => match v.model.desk.tile(*slot) {
            Some(tile) => widgets::over(home, end(&v, tile), true, Message::Back),
            None => home,
        },
        Some(Sheet::Open { kind, account, problem, game, .. }) => match v.model.picked() {
            Some(machine) => widgets::over(home, picker(&v, machine, *kind, account, problem.as_deref(), game), false, Message::Back),
            None => home,
        },
        None => home,
    }
}

fn running<'a>(sessions: usize) -> Option<Element<'a, Message>> {
    let words = match sessions {
        0 => return None,
        1 => "· 1 session running".to_owned(),
        n => format!("· {n} sessions running"),
    };
    Some(muted(words))
}

fn muted<'a>(words: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, Message> {
    styled(words, ts::CAPTION).color(PALETTE.ink_muted).into()
}

/// Which keys to use where the keyboard is.
fn hints<'a>(model: &Model) -> Vec<Element<'a, Message>> {
    let tab = widgets::hint("Tab", "Next area");
    match model.focus {
        Some(Control::Sessions) => {
            let ended = matches!(model.desk.stop(), Stop::Reconnect(_) | Stop::Close(_));
            let delete = if ended { "Close" } else { "End session…" };
            let mut hints = vec![row![widgets::hint("←", ""), widgets::hint("→", "Move")].into()];
            if model.desk.stop() != Stop::Home {
                let does = match model.desk.stop() {
                    Stop::Rebase => "Open it",
                    _ if ended => "Choose",
                    _ => "Switch to it",
                };
                hints.push(widgets::hint("Enter", does));
            }
            if !matches!(model.desk.stop(), Stop::Home | Stop::Rebase) {
                hints.push(widgets::hint("Del", delete));
            }
            hints.push(tab);
            hints
        }
        _ if model.machines().is_empty() => Vec::new(),
        _ => vec![widgets::hint("Enter", "Choose a session type"), widgets::hint("→", "Session buttons"), tab],
    }
}

fn main<'a>(v: &View<'a>) -> Element<'a, Message> {
    let mut content = column![].width(size::CONTENT_MAX);
    if let Some(banner) = trouble(v) {
        content = content.push(banner).push(space().height(sp::S6));
    }
    content = content.extend([
        row![styled("Sessions", ts::HEADING), space().width(Length::Fill), how_to_switch()].align_y(Alignment::Center).into(),
        space().height(sp::S3).into(),
        sessions(v),
        space().height(sp::S8).into(),
        styled("Your machines", ts::HEADING).into(),
        space().height(sp::S3).into(),
        match v.list {
            Some(list) if list.machines.is_empty() => empty(),
            Some(list) => machines(v, list),
            None => waiting(v),
        },
    ]);

    // The ring around what has the keyboard needs some room below the last row too.
    let padding = iced::Padding { top: sp::S8, bottom: sp::S2, ..iced::Padding::ZERO };
    scrollable(container(content).padding(padding).center_x(Length::Fill)).id(CONTENT).height(Length::Fill).into()
}

fn how_to_switch<'a>() -> Element<'a, Message> {
    let plus = || muted("+");
    row![
        muted("Switch any time with"),
        kbd("Ctrl", false),
        plus(),
        kbd("Alt", false),
        plus(),
        kbd(session::key(1), false),
        muted("to"),
        kbd(session::key(*SLOTS.end()), false),
    ]
    .spacing(sp::S1)
    .align_y(Alignment::Center)
    .into()
}

/// The strip: Home's own tile, and one for each session.
fn sessions<'a>(v: &View<'a>) -> Element<'a, Message> {
    let p = PALETTE;
    let at = (v.model.focus == Some(Control::Sessions)).then(|| v.model.desk.stop());
    let here = column![
        tile_top(Some(kbd(session::key(1), true).into()), icon(Icon::Home, topbar::ICON, p.ink), "Home"),
        muted("Showing"),
        muted("Ctrl+Alt+F1 returns here"),
    ];
    let here = tile(here, p.surface_selected, p.accent);
    let mut tiles = vec![widgets::focus_ring(here, radius::LG, at == Some(Stop::Home))];
    if !v.model.desk.rebase().is_some_and(|(_, tile)| tile.has_begun()) {
        tiles.push(rebase_tile(v, at));
    }
    tiles.extend(v.model.desk.tiles().map(|(slot, tile)| session_tile(v, slot, tile, at)));

    let mut strip = column![].spacing(sp::S6);
    let mut tiles = tiles.into_iter().peekable();
    while tiles.peek().is_some() {
        let mut line = row![].spacing(sp::S6);
        for _ in 0..COLUMNS {
            line = line.push(tiles.next().unwrap_or_else(|| space().width(Length::Fill).into()));
        }
        strip = strip.push(line);
    }
    strip.into()
}

fn tile_top<'a>(key: Option<Element<'a, Message>>, glyph: Svg<'a>, name: &'a str) -> Element<'a, Message> {
    row![key, glyph, styled(name, ts::BODY_STRONG).wrapping(Wrapping::None)]
        .spacing(sp::S2)
        .align_y(Alignment::Center)
        .into()
}

fn tile_inside<'a>(lines: iced::widget::Column<'a, Message>) -> Element<'a, Message> {
    // A zero-width strut holds the tile at its minimum height.
    let strut = space().width(0).height(TILE_MIN_HEIGHT - 2.0 * pad(sp::S3));
    row![strut, lines.spacing(sp::S2).width(Length::Fill).clip(true)].into()
}

fn tile<'a>(lines: iced::widget::Column<'a, Message>, fill: iced::Color, line: iced::Color) -> Element<'a, Message> {
    container(tile_inside(lines)).padding([pad(sp::S3), pad(sp::S4)]).width(Length::Fill).style(filled(fill, Some(line), radius::LG)).into()
}

fn session_tile<'a>(v: &View<'a>, slot: u8, session: &'a Tile, at: Option<Stop>) -> Element<'a, Message> {
    let p = PALETTE;
    let (glyph, kind) = match session.open {
        Open::Terminal(_) => (icon(Icon::Terminal, topbar::ICON, p.ink), "Terminal"),
        Open::Game(_) => (icon(Icon::Game, topbar::ICON, p.ink), "Game streaming"),
        Open::Rebase => (drawn(REBASE, topbar::ICON, p.ink), "Editor"),
    };
    let top = tile_top(Some(kbd(session::key(slot), false).into()), glyph, session.open.name());
    let time = |at: i64| v.clock.last_seen(Timestamp::from_millisecond(at).unwrap_or(v.now), v.now);
    let now = |which, words| row![muted(format!("{kind} ·")), widgets::mark(which), muted(words)].spacing(TIGHT).align_y(Alignment::Center);
    let (state, more) = match &session.state {
        State::Connected => {
            let more = match session.unsaved.len() {
                0 => session.started.map(|at| format!("Started {}", time(at))),
                1 => Some("1 file isn't saved".to_owned()),
                count => Some(format!("{count} files aren't saved")),
            };
            let words = match session.open {
                Open::Rebase => "Open",
                Open::Game(_) => "Streaming",
                Open::Terminal(_) => "Connected",
            };
            (now(Mark::Online, words), more)
        }
        State::Reconnecting { since, .. } | State::SignedOut { since } => {
            (now(Mark::Connecting, "Reconnecting…"), Some(format!("Lost the connection at {}", time(*since))))
        }
        State::Connecting | State::Finished | State::Failed { .. } => (now(Mark::Connecting, "Connecting…"), None),
        State::Ended { why } => {
            let mark = container(icon(Icon::Alert, TILE_ALERT, p.status_error)).center_y(ts::CAPTION.line_height);
            let why = row![mark, styled(format!("Ended: {why}"), ts::CAPTION).color(p.status_error)].spacing(TIGHT);
            let press = |label, kind, stop| widgets::push(label, kind, at == Some(stop), Message::PressIn(Press::Stop(stop)));
            let buttons = row![
                press(if session.open == Open::Rebase { "Open again" } else { "Reconnect" }, Kind::Secondary, Stop::Reconnect(slot)),
                press("Close", Kind::Quiet, Stop::Close(slot)),
            ];
            return tile(column![top, muted(kind), why, buttons.spacing(sp::S2)], p.surface, p.line);
        }
    };
    pressed_tile(column![top, state, more.map(muted)], Stop::Session(slot), at)
}

/// Rebase while it doesn't run. It has a key only then.
fn rebase_tile<'a>(v: &View<'a>, at: Option<Stop>) -> Element<'a, Message> {
    let p = PALETTE;
    let state = match v.model.desk.rebase_failure() {
        _ if v.model.desk.rebase().is_some() => row![widgets::mark(Mark::Connecting), muted("Opening…")].spacing(TIGHT).align_y(Alignment::Center).into(),
        Some(why) => {
            let mark = container(icon(Icon::Alert, TILE_ALERT, p.status_error)).center_y(ts::CAPTION.line_height);
            row![mark, styled(why, ts::CAPTION).color(p.status_error)].spacing(TIGHT).into()
        }
        None => muted("Files on your machines"),
    };
    let top = tile_top(None, drawn(REBASE, topbar::ICON, p.ink), "Rebase");
    pressed_tile(column![top, muted("Editor"), state], Stop::Rebase, at)
}

/// A tile that is one button.
fn pressed_tile<'a>(lines: iced::widget::Column<'a, Message>, stop: Stop, at: Option<Stop>) -> Element<'a, Message> {
    let p = PALETTE;
    let control = button(tile_inside(lines))
        .padding([pad(sp::S3), pad(sp::S4)])
        .width(Length::Fill)
        .style(move |_, status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(if over { p.surface_hover } else { p.surface }.into()),
                text_color: p.ink,
                border: Border { color: p.line, width: size::BORDER_WIDTH, radius: radius::LG.into() },
                ..button::Style::default()
            }
        })
        .on_press(Message::PressIn(Press::Stop(stop)));
    widgets::focus_ring(control, radius::LG, at == Some(stop))
}

/// There is no network, or the server has stopped answering.
/// One at a time, and what is worse comes first.
fn trouble<'a>(v: &View<'a>) -> Option<Element<'a, Message>> {
    if let Some(notice @ (Notice::Critical(_) | Notice::Ending(..))) = v.battery.notice {
        let (strong, more) = battery::words(notice);
        return Some(widgets::banner(Icon::BatteryEmpty, strong, more, None));
    }
    let press = |label, control| widgets::push(label, Kind::Secondary, v.model.focus == Some(control), Message::Press(control));
    if v.model.wifi.no_network() {
        let showing = match v.list {
            Some(list) => format!("Showing the list from {}.", v.clock.time(list.at)),
            None => "Sunday needs Wi-Fi to get your machines.".to_owned(),
        };
        let choose = press("Choose a network", Control::ChooseNetwork);
        return Some(widgets::banner(Icon::WifiOff, "No network.".to_owned(), showing, Some(choose)));
    }
    v.model.outage()?;
    let showing = match v.list {
        Some(list) => format!("Showing the list from {}. Sunday keeps trying.", v.clock.time(list.at)),
        None => "Sunday keeps trying.".to_owned(),
    };
    let retry = press("Try now", Control::Retry);
    Some(widgets::banner(Icon::Alert, "Can't reach your machine list.".to_owned(), showing, Some(retry)))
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
    let at = v.model.desk.row(&list.machines).filter(|_| v.model.focus == Some(Control::Machines));
    let rows = list.machines.len();
    let rows = list.machines.iter().enumerate().map(|(i, machine)| {
        let focus = at.filter(|(here, _)| here.id() == machine.id()).map(|(_, button)| button);
        machine_row(v, machine, widgets::row_corners(i, rows), focus)
    });
    container(widgets::list(rows)).width(Length::Fill).style(filled(PALETTE.surface, None, radius::LG)).into()
}

/// `focus`: the keyboard is on the row, or on one of its buttons.
fn machine_row<'a>(v: &View<'a>, machine: &'a Machine, corners: iced::border::Radius, focus: Option<Option<RowButton>>) -> Element<'a, Message> {
    let p = PALETTE;
    let terminal = v.model.desk.terminal(machine.id());
    let lead = if machine.connected { p.ink } else { p.ink_muted };
    let text = column![styled(machine.name(), ts::BODY_STRONG).wrapping(Wrapping::None), status_line(v, machine)]
        .width(Length::Fill)
        .clip(true);
    let buttons = v.model.desk.buttons(machine);
    let press = |button| Message::PressIn(Press::Button(machine.id().to_owned(), button));
    let on = |button| focus == Some(Some(button));
    let account = buttons
        .contains(&RowButton::Account)
        .then(|| widgets::push("Account…", Kind::Quiet, on(RowButton::Account), press(RowButton::Account)));
    let action = match terminal {
        OnMachine::Opening(_) => widgets::push("Cancel", Kind::Secondary, on(RowButton::Terminal), press(RowButton::Terminal)),
        _ => {
            let does = buttons.contains(&RowButton::Terminal).then(|| press(RowButton::Terminal));
            widgets::push_icon(Icon::Terminal, "Terminal", Kind::Secondary, on(RowButton::Terminal), does)
        }
    };
    let game = buttons.contains(&RowButton::Game).then(|| match v.model.desk.game(machine.id()) {
        OnMachine::Opening(_) => widgets::push("Cancel", Kind::Secondary, on(RowButton::Game), press(RowButton::Game)),
        _ => widgets::push_icon(Icon::Game, "Game", Kind::Secondary, on(RowButton::Game), Some(press(RowButton::Game))),
    });
    let actions = row![account, action, game].spacing(sp::S2);
    let content = row![icon(Icon::Machine, size::ICON_SIZE, lead), text, actions].spacing(sp::S4).align_y(Alignment::Center);
    let choose = machine.connected.then(|| Message::PressIn(Press::Row(machine.id().to_owned())));
    let row = widgets::list_row(content, size::ROW_HEIGHT_TALL, corners, focus == Some(None), choose);
    if v.model.picked().is_some_and(|picked| picked.id() == machine.id()) {
        let fill = move |_: &iced::Theme| container::Style {
            background: Some(p.surface_selected.into()),
            border: Border { radius: corners, ..Border::default() },
            ..container::Style::default()
        };
        return container(row).style(fill).into();
    }
    row
}

/// What is going on with a machine, under its name: one being opened, or one that couldn't be,
/// before what runs.
fn status_line<'a>(v: &View<'a>, machine: &'a Machine) -> Element<'a, Message> {
    let system = system(&machine.platform);
    let after = |words: &str| system.map_or(words.to_owned(), |system| format!("{words} · {system}"));
    let kinds = [(session::Kind::Terminal, "Terminal", "Can't open a terminal"), (session::Kind::Game, "Game streaming", "Can't stream")];
    let now = kinds.map(|(kind, label, failed)| (v.model.desk.on(machine.id(), kind), label, failed));
    if let Some((_, label, _)) = now.iter().find(|(on, ..)| matches!(on, OnMachine::Opening(_))) {
        let line = row![widgets::mark(Mark::Connecting), muted(format!("{} · {label}", after("Connecting…")))];
        return line.spacing(TIGHT).align_y(Alignment::Center).into();
    }
    if let Some((OnMachine::Failed(why), _, failed)) = now.iter().find(|(on, ..)| matches!(on, OnMachine::Failed(_))) {
        let what = styled(*failed, ts::CAPTION).color(PALETTE.status_error);
        let line = row![icon(Icon::Alert, widgets::SMALL_ICON, PALETTE.status_error), what, muted(format!("· {}", after(why)))];
        return line.spacing(TIGHT).align_y(Alignment::Center).into();
    }
    let mark = widgets::mark(if machine.connected { Mark::Online } else { Mark::Offline });
    let mut line = row![mark, muted(status_words(machine, v.clock, v.now))];
    for (on, label, _) in now {
        if let OnMachine::Running(slot) = on {
            line = line.push(muted("· Running on")).push(kbd(session::key(slot), false)).push(muted(label));
        }
    }
    line.spacing(TIGHT).align_y(Alignment::Center).into()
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
    } else {
        if let Err(why) = machine.terminal() {
            words.push(format!("no terminals: {why}"));
        }
        // Its agent tells of Sunshine, but it can't be streamed from: why there's no Game.
        if let Some(Err(why)) = machine.sunshine() {
            words.push(format!("no game streaming: {why}"));
        }
    }
    words.join(" · ")
}

/// Opens a session on a machine (SessionPicker): the kinds it offers, then what the chosen one
/// needs. A terminal asks for the account, which the design has no place for yet. A game pairs
/// with Sunshine first if it has to, and then asks which of its apps to stream.
fn picker<'a>(v: &View<'a>, machine: &'a Machine, kind: session::Kind, account: &'a str, problem: Option<&'a str>, game: &'a Game) -> Element<'a, Message> {
    let p = PALETTE;
    let name = machine.name();
    let controls = v.model.controls();
    let focused = |control| v.model.focus == Some(control);
    let press = |label, kind, control| widgets::push(label, kind, focused(control), Message::Press(control));

    let mark = widgets::mark(if machine.connected { Mark::Online } else { Mark::Offline });
    let status = row![mark, muted(status_words(machine, v.clock, v.now))].spacing(TIGHT).align_y(Alignment::Center);
    let mut panel = column![column![styled(format!("Open a session on {name}"), ts::TITLE), status]].spacing(sp::S4);
    let kinds = model::kinds(machine);
    let running = matches!(v.model.desk.on(machine.id(), kind), OnMachine::Running(_));
    let refusal = v.model.refusal().filter(|_| !running);
    // With a reason not to, a kind is only there to choose another.
    if kinds.len() > 1 || (!kinds.is_empty() && refusal.is_none()) {
        let choices = kinds.iter().enumerate().map(|(at, each)| choice(v, machine, at, *each, *each == kind));
        panel = panel.push(iced::widget::Column::with_children(choices).spacing(sp::S1));
    }

    if let Some(refusal) = refusal {
        panel = panel.push(styled(refusal, ts::BODY));
        panel = panel.push(container(press("Cancel", Kind::Secondary, Control::Cancel)).align_right(Length::Fill));
        return container(panel).width(PICKER_WIDTH).padding(sp::S6).style(floating(p.surface_raised, None, radius::XL, shadow::RAISED)).into();
    }
    if controls.contains(&Control::Field) {
        let field = Field {
            id: v.model.field().expect("it is one of the controls"),
            label: format!("Account on {name}").into(),
            value: account,
            help: Some(if machine.asks_password(account.trim()) {
                "The name you sign in to it with. Its password is asked for there."
            } else {
                "This machine opens it without a password."
            }),
            error: problem,
            focused: focused(Control::Field),
            locked: false,
            secret: None,
        };
        panel = panel.push(widgets::field(field, Message::Typed, Message::Press(Control::Open)));
    }
    if kind == session::Kind::Game && !running {
        panel = panel.push(game_part(v, name, game));
    }
    let mut actions = row![].spacing(sp::S2);
    for (control, label, look) in [
        (Control::PairAgain, "Pair again", Kind::Secondary),
        (Control::Retry, "Try again", Kind::Secondary),
        (Control::Cancel, "Cancel", Kind::Secondary),
        (Control::Open, "Open", Kind::Primary),
    ] {
        if controls.contains(&control) {
            actions = actions.push(press(label, look, control));
        }
    }
    panel = panel.push(row![widgets::hint("Esc", "Close"), space().width(Length::Fill), actions].align_y(Alignment::Center));
    container(panel).width(PICKER_WIDTH).padding(sp::S6).style(floating(p.surface_raised, None, radius::XL, shadow::RAISED)).into()
}

/// The digits that choose a kind of session.
const NUMBERS: [&str; 3] = ["1", "2", "3"];

/// A kind of session in the picker. The chosen one is filled and checked.
fn choice<'a>(v: &View<'a>, machine: &'a Machine, at: usize, kind: session::Kind, chosen: bool) -> Element<'a, Message> {
    let p = PALETTE;
    let name = machine.name();
    let (glyph, title) = match kind {
        session::Kind::Terminal => (Icon::Terminal, "Terminal"),
        session::Kind::Game => (Icon::Game, "Game streaming"),
    };
    let what: Element<'a, Message> = match v.model.desk.on(machine.id(), kind) {
        OnMachine::Running(slot) => {
            row![muted("Running on"), kbd(session::key(slot), false), muted("· Enter switches to it.")].spacing(sp::S1).align_y(Alignment::Center).into()
        }
        _ => muted(match kind {
            session::Kind::Terminal => format!("A command line on {name}."),
            session::Kind::Game => format!("Games and apps from {name}, on this screen."),
        }),
    };
    let check = chosen.then(|| icon(Icon::Check, size::ICON_SIZE, p.accent));
    let line = row![kbd(NUMBERS[at], false), icon(glyph, size::ICON_SIZE, p.ink), column![styled(title, ts::BODY_STRONG), what].width(Length::Fill), check];
    let control = button(container(line.spacing(sp::S3).align_y(Alignment::Center)).center_y(Length::Fill))
        .width(Length::Fill)
        .height(CHOICE_HEIGHT)
        .padding([0.0, pad(sp::S3)])
        .style(move |_, status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let background = if chosen { Some(p.surface_selected) } else { over.then_some(p.surface_hover) };
            let line = if chosen { p.accent } else { iced::Color::TRANSPARENT };
            button::Style {
                background: background.map(Into::into),
                text_color: p.ink,
                border: Border { color: line, width: size::BORDER_WIDTH, radius: radius::MD.into() },
                ..button::Style::default()
            }
        })
        .on_press(Message::Press(Control::Choice(kind)));
    widgets::focus_ring(control, radius::MD, v.model.focus == Some(Control::Choice(kind)))
}

/// How far the picker is with a game: asking, pairing, or what there is to stream.
fn game_part<'a>(v: &View<'a>, name: &'a str, game: &'a Game) -> Element<'a, Message> {
    let p = PALETTE;
    match game {
        Game::None => space().into(),
        Game::Looking { .. } => widgets::working(format!("Asking Sunshine on {name} what it offers…")),
        Game::Pairing { pin, .. } => column![
            styled(format!("This device has to pair with Sunshine on {name} first. In Sunshine's web page there, open PIN and enter:"), ts::BODY),
            container(spaced(pin, ts::CODE_PAIRING)).center_x(Length::Fill),
            widgets::working("Waiting for it to be entered…"),
        ]
        .spacing(sp::S3)
        .into(),
        Game::Apps { apps, .. } if apps.is_empty() => {
            styled(format!("Sunshine on {name} offers nothing to stream. Add an app in its web page, then try again."), ts::BODY).into()
        }
        Game::Apps { apps, at, .. } => {
            let rows = apps.iter().enumerate().map(|(i, app)| {
                let corners = widgets::row_corners(i, apps.len());
                widgets::row_button(styled(app.as_str(), ts::BODY), size::ROW_HEIGHT, sp::S3, corners, i == *at, false, Some(Message::App(i)))
            });
            let list = container(widgets::list(rows)).width(Length::Fill).style(filled(p.surface, None, radius::MD));
            column![muted("Stream"), widgets::focus_ring(list, radius::MD, v.model.focus == Some(Control::Apps))].spacing(sp::S2).into()
        }
        Game::Failed { why, .. } => widgets::alert(why, ts::BODY),
    }
}

/// One below the other, as many as there is room for.
pub fn names(all: &[String]) -> String {
    const MOST: usize = 6;
    if all.len() <= MOST {
        return all.join("\n");
    }
    let shown = MOST - 1;
    format!("{}\nand {} more", all[..shown].join("\n"), all.len() - shown)
}

/// Asks before a session is ended.
fn end<'a>(v: &View<'a>, session: &Tile) -> Element<'a, Message> {
    let name = session.open.name();
    let press = |label, control| widgets::push(label, Kind::Secondary, v.model.focus == Some(control), Message::Press(control));
    let main = |label| widgets::push(label, Kind::Primary, v.model.focus == Some(Control::EndSession), Message::Press(Control::EndSession));
    if !session.unsaved.is_empty() {
        let show = widgets::push("Show Rebase", Kind::Primary, v.model.focus == Some(Control::ShowSession), Message::Press(Control::ShowSession));
        let body = vec!["Changes in these files are lost if it closes now:".to_owned(), names(&session.unsaved)];
        return widgets::dialog("Close Rebase without saving?".to_owned(), body, vec![press("Cancel", Control::Cancel), press("Close without saving", Control::EndSession), show]);
    }
    if session.open == Open::Rebase {
        let body = vec!["Nothing changes on your machines.".to_owned()];
        return widgets::dialog("Close Rebase?".to_owned(), body, vec![press("Cancel", Control::Cancel), main("Close Rebase")]);
    }
    if let Open::Game(stream) = &session.open {
        let body = vec![format!("The stream of {} closes here. Sunday doesn't quit it on {name}.", stream.app)];
        return widgets::dialog(format!("End the Game streaming session on {name}?"), body, vec![press("Cancel", Control::Cancel), main("End session")]);
    }
    let body = if session.state == State::Connected {
        vec![format!("The terminal closes, and what runs in it on {name} stops."), format!("Nothing else on {name} changes.")]
    } else {
        vec![
            format!("Sunday can't reach {name} now, so this only closes the session here."),
            format!("What runs in the terminal on {name} goes on. Opening a terminal there later brings it back."),
        ]
    };
    widgets::dialog(format!("End the Terminal session on {name}?"), body, vec![press("Cancel", Control::Cancel), main("End session")])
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
    fn a_long_list_is_cut_short() {
        let all: Vec<String> = (1..=8).map(|n| n.to_string()).collect();
        assert_eq!(names(&all[..6]), "1\n2\n3\n4\n5\n6");
        assert_eq!(names(&all), "1\n2\n3\n4\n5\nand 3 more");
    }

    #[test]
    fn machine_status() {
        let clock = Clock::utc();
        let now: Timestamp = "2026-12-12T15:00:00Z".parse().unwrap();
        for (json, words) in [
            (r#"{"clientId":"a","connected":true,"platform":"darwin","lastPong":0,"capabilities":{"login":{"state":"enabled"}}}"#, "Online · macOS"),
            (
                r#"{"clientId":"a","connected":true,"platform":"Microsoft Windows 11 Pro","lastPong":0,"capabilities":{"login":{"state":"unavailable","detail":"not on Windows"}}}"#,
                "Online · Windows · no terminals: not on Windows",
            ),
            (r#"{"clientId":"a","connected":true,"lastPong":0}"#, "Online · no terminals: its agent doesn't offer them yet"),
            (
                r#"{"clientId":"a","connected":true,"platform":"darwin","lastPong":0,"capabilities":{"login":{"state":"enabled"},"sunshine":{"state":"unavailable","detail":"nothing answers on port 47989"}}}"#,
                "Online · macOS · no game streaming: nothing answers on port 47989",
            ),
            (
                r#"{"clientId":"a","connected":true,"platform":"darwin","lastPong":0,"capabilities":{"login":{"state":"enabled"},"sunshine":{"state":"enabled","meta":{"address":"192.168.1.20","port":47989}}}}"#,
                "Online · macOS",
            ),
            (r#"{"clientId":"a","connected":false,"platform":"ubuntu","lastPong":1797084120000}"#, "Offline · ubuntu · last seen 14:02"),
            (r#"{"clientId":"a","connected":false,"lastPong":0}"#, "Offline · never seen"),
        ] {
            let machine: Machine = serde_json::from_str(json).unwrap();
            assert_eq!(status_words(&machine, &clock, now), words);
        }
    }
}
