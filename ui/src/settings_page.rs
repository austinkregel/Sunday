//! The Settings pages (canvas components Settings, AppearanceSetting and SoundSetting): one
//! column of groups of rows under the top bar. The design has no Time zone row and no About
//! page; they are made like the rest.
//!
//! Left out until something backs them: Theme (Sunday is drawn dark only) and Powerwash.

use iced::widget::{Svg, column, container, row, space};
use iced::{Alignment, Element, Length};

use crate::Message;
use crate::battery::News;
use crate::clock::Clock;
use crate::cues::Family;
use crate::home;
use crate::icons::{Icon, icon};
use crate::model::{Control, Model};
use crate::panel::TITLE;
use crate::settings::{self, About, Group, Item, Open, Page, Question};
use sunday_kit::environment::Source;
use crate::style::tokens::{radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, styled};
use crate::topbar;
use crate::widgets::{self, Kind, SMALL_ICON};

/// The part that scrolls, if the page is longer than the screen.
pub const CONTENT: &str = "settings";

pub struct View<'a> {
    pub clock: &'a Clock,
    pub clock_label: &'a str,
    pub battery: News,
    pub model: &'a Model,
    pub open: &'a Open,
    pub about: &'a About,
}

pub fn view<'a>(v: View<'a>) -> Element<'a, Message> {
    let (title, groups) = match v.open.page {
        Page::Main => ("Settings", main(&v)),
        Page::Sound => ("Sound", sound(&v)),
        Page::About => ("About this device", about(&v)),
        Page::Lock => ("Lock", lock(&v)),
    };
    let leave = if v.open.page == Page::Main { "Close" } else { "Back" };
    let leave = widgets::push(leave, Kind::Quiet, v.model.focus == Some(Control::Close), Message::Press(Control::Close));
    let heading = row![styled(title, TITLE), space().width(Length::Fill), leave].align_y(Alignment::Center).padding([0.0, sp::S4]);
    let content = column![heading].extend(groups).spacing(sp::S6).width(size::SETTINGS_WIDTH);
    // The ring around what has the keyboard needs some room below the last row too.
    let padding = iced::Padding { top: sp::S8, bottom: sp::S2, ..iced::Padding::ZERO };
    let page = column![
        topbar::view(home::here(v.model), v.clock_label, v.battery, v.model),
        widgets::scrolling(CONTENT, container(content).padding(padding).center_x(Length::Fill)).height(Length::Fill),
        space().height(sp::S6),
        container(iced::widget::Row::from_vec(hints(&v)).spacing(sp::S6)).center_x(Length::Fill),
        space().height(sp::S8),
    ]
    .into();
    match v.open.asking {
        Some(question) => widgets::over(page, ask(&v, question), true, Message::Back),
        None => page,
    }
}

/// The question before signing out, or before changing the server (Dialog).
fn ask<'a>(v: &View<'a>, question: Question) -> Element<'a, Message> {
    let model = v.model;
    let press = |label, kind, control| widgets::push(label, kind, model.focus == Some(control), Message::Press(control));
    let sessions = match model.desk.running() {
        0 => None,
        1 => Some("Your open session will close.".to_owned()),
        n => Some(format!("Your {n} open sessions will close.")),
    };
    let unsaved = model.desk.tiles().any(|(_, tile)| !tile.unsaved.is_empty()).then(|| "Changes in Rebase that aren't saved are lost.".to_owned());
    let (title, last, main) = match question {
        Question::SignOut => (
            "Sign out?",
            "Sunday keeps your email and asks for your key again. To sign in as somebody else, choose Use a different email there.",
            "Sign out",
        ),
        Question::ChangeServer => (
            "Change the server?",
            "You are signed out first. Sunday then asks for the new server's address, with this one filled in. Until another one answers, this one stays set.",
            "Change server",
        ),
    };
    let body = sessions.into_iter().chain(unsaved).chain([last.to_owned()]).collect();
    widgets::dialog(title.to_owned(), body, vec![press("Cancel", Kind::Secondary, Control::Cancel), press(main, Kind::Primary, Control::Confirm)])
}

fn hints<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    if v.open.asking.is_some() {
        return vec![widgets::hint("Tab", "Move"), widgets::hint("Esc", "Cancel")];
    }
    let back = widgets::hint("Esc", if v.open.page == Page::Main { "Close" } else { "Back" });
    let up_down = || row![widgets::hint("↑", ""), widgets::hint("↓", "Move")].into();
    let group = match v.model.focus {
        Some(Control::Rows(group)) => group,
        _ if v.open.page == Page::About => return vec![back],
        _ => return vec![widgets::hint("Tab", "Move"), back],
    };
    let tab = widgets::hint("Tab", "Next group");
    match v.open.item(group) {
        Item::Volume => vec![row![widgets::hint("←", ""), widgets::hint("→", "Volume")].into(), tab, back],
        Item::Family(_) if v.open.play => vec![widgets::hint("Enter", "Play"), widgets::hint("←", "Switch"), tab, back],
        Item::Family(_) => vec![up_down(), widgets::hint("Space", "Switch"), widgets::hint("→", "Play"), tab, back],
        Item::ShowDate | Item::Hours24 => vec![up_down(), widgets::hint("Space", "Switch"), tab, back],
        Item::LockAfter(_) => vec![up_down(), widgets::hint("Enter", "Choose"), back],
        _ if group.items().len() > 1 => vec![up_down(), widgets::hint("Enter", "Open"), tab, back],
        _ => vec![widgets::hint("Enter", "Open"), tab, back],
    }
}

/// A heading and its rows, with a caption under them.
fn group<'a>(title: &'a str, rows: Vec<Element<'a, Message>>, caption: Option<String>) -> Element<'a, Message> {
    let heading = container(styled(title, ts::LABEL).color(PALETTE.ink_muted)).padding([0.0, sp::S4]);
    let rows = container(widgets::list(rows)).style(filled(PALETTE.surface, None, radius::LG));
    column![heading, rows].push(caption.map(muted)).spacing(sp::S2).into()
}

fn muted<'a>(words: String) -> Element<'a, Message> {
    container(styled(words, ts::CAPTION).color(PALETTE.ink_muted)).padding([0.0, sp::S4]).into()
}

/// What a row says: its title, and what it is about under that.
fn words<'a>(title: String, about: Option<&'a str>) -> Element<'a, Message> {
    let mut words = column![styled(title, ts::BODY_STRONG)];
    if let Some(about) = about {
        words = words.push(styled(about, ts::CAPTION).color(PALETTE.ink_muted));
    }
    words.width(Length::Fill).into()
}

/// A row that opens something: what is there now, and the chevron.
fn opens<'a>(now: String) -> Element<'a, Message> {
    row![styled(now, ts::CAPTION).color(PALETTE.ink_muted), icon(Icon::Chevron, SMALL_ICON, PALETTE.ink_muted)].spacing(sp::S2).align_y(Alignment::Center).into()
}

/// A row of a group, pressed by Enter while the keyboard is on it, or by a click.
fn setting<'a>(v: &View<'a>, group: Group, item: Item, lead: Option<Svg<'a>>, words: Element<'a, Message>, trail: Element<'a, Message>) -> Element<'a, Message> {
    let rows = group.items();
    let at = rows.iter().position(|i| *i == item).expect("the row is in its group");
    let here = v.model.focus == Some(Control::Rows(group)) && v.open.item(group) == item;
    let tall = !matches!(item, Item::Wifi | Item::Sound | Item::Lock | Item::TimeZone | Item::About | Item::LockAfter(_));
    let content = row![].push(lead).push(words).push(trail).spacing(sp::S4).align_y(Alignment::Center);
    let height = if tall { size::ROW_HEIGHT_TALL } else { size::ROW_HEIGHT };
    // The keyboard is on the Play button in the row, not on the row.
    let ringed = here && !(v.open.play && matches!(item, Item::Family(_)));
    widgets::setting_row(content, height, widgets::row_corners(at, rows.len()), ringed, Some(Message::Row(item)))
}

fn main<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    let model = v.model;
    let mut groups = Vec::new();
    if v.open.page.groups(model.wifi.known()).contains(&Group::Network) {
        let (glyph, name) = topbar::network_state(&model.wifi);
        // A cable has no icon, as in the top bar.
        let lead = glyph.map(|glyph| icon(glyph, size::ICON_SIZE, PALETTE.ink));
        let wifi = setting(v, Group::Network, Item::Wifi, lead, words("Wi-Fi".to_owned(), None), opens(name.to_owned()));
        groups.push(group("Network", vec![wifi], None));
    }
    let switch = |item, title: &str, about: &'a str, on| setting(v, Group::Appearance, item, None, words(title.to_owned(), Some(about)), widgets::switch(on));
    let look = model.appearance;
    groups.push(group(
        "Appearance",
        vec![
            switch(Item::ShowDate, "Show the date", "The weekday, day and month before the time.", look.date),
            switch(Item::Hours24, "24-hour time", "14:05 instead of 2:05 PM.", look.hours24),
        ],
        Some(format!("The top bar shows {}.", v.clock_label)),
    ));
    groups.push(group("Account", vec![account(v), server(v)], None));
    let volume = match model.volume.level() {
        Some(_) => format!("Volume {}%", model.volume.percent()),
        None => "Sound off".to_owned(),
    };
    let name = match &v.about.name {
        Ok(name) => format!(" · {name}"),
        Err(_) => String::new(),
    };
    groups.push(group(
        "This device",
        vec![
            setting(v, Group::Device, Item::Sound, None, words("Sound".to_owned(), None), opens(volume)),
            setting(v, Group::Device, Item::Lock, None, words("Lock".to_owned(), None), opens(match model.lock.after {
                Some(seconds) => format!("After {}", settings::duration(seconds)),
                None => "The guard hasn't said yet".to_owned(),
            })),
            setting(v, Group::Device, Item::TimeZone, None, words("Time zone".to_owned(), None), opens(v.clock.place())),
            setting(v, Group::Device, Item::About, None, words("About this device".to_owned(), None), opens(format!("Sunday {}{name}", v.about.version))),
        ],
        None,
    ));
    groups
}

fn account<'a>(v: &View<'a>) -> Element<'a, Message> {
    let model = v.model;
    let email = model.email.as_deref().expect("Settings are only for somebody who has signed in");
    let about = match model.desk.running() {
        0 => "No sessions are open.".to_owned(),
        1 => "Signing out closes your open session.".to_owned(),
        n => format!("Signing out closes your {n} open sessions."),
    };
    let button = widgets::push_icon(Icon::Signout, "Sign out…", Kind::Secondary, false, Some(Message::Row(Item::Account)));
    let words = column![styled(format!("Signed in as {email}"), ts::BODY_STRONG), styled(about, ts::CAPTION).color(PALETTE.ink_muted)].width(Length::Fill);
    setting(v, Group::Account, Item::Account, None, words.into(), button)
}

/// Which server the device signs in to. Only one that the device asked for can be changed here.
fn server<'a>(v: &View<'a>) -> Element<'a, Message> {
    let (server, source) = v.model.server.as_ref().expect("somebody who has signed in did so on a server");
    let trail: Element<'a, Message> = match source {
        Source::Device => widgets::push("Change…", Kind::Secondary, false, Message::Row(Item::Server)),
        Source::Image => styled("Set by this image", ts::CAPTION).color(PALETTE.ink_muted).into(),
    };
    let words = column![styled("Server", ts::BODY_STRONG), styled(server.host().to_owned(), ts::CAPTION).color(PALETTE.ink_muted)].width(Length::Fill);
    setting(v, Group::Account, Item::Server, None, words.into(), trail)
}

fn sound<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    let model = v.model;
    let slider = widgets::slider(model.volume.percent(), model.volume.level().is_none(), Message::Slide);
    let volume = setting(v, Group::Volume, Item::Volume, None, words("Volume".to_owned(), Some("How loud Sunday's sounds play on this device.")), slider);
    let family = |family: Family, title: &str, about: &'a str| {
        let item = Item::Family(family);
        let play = v.model.focus == Some(Control::Rows(Group::Families)) && v.open.item(Group::Families) == item && v.open.play;
        let trail = row![widgets::push("Play", Kind::Secondary, play, Message::Sample(family)), widgets::switch(model.families.plays(family))].spacing(sp::S4).align_y(Alignment::Center);
        setting(v, Group::Families, item, None, words(title.to_owned(), Some(about)), trail.into())
    };
    vec![
        group("Volume", vec![volume], None),
        group(
            "Which sounds play",
            vec![
                family(Family::Attention, "Attention", "Charger plugged in or out, battery low or almost empty."),
                family(Family::Service, "Service", "Wi-Fi and your Sunday server: connected, lost, back. A session that drops."),
                family(Family::Feedback, "Feedback", "Signed in, a session connected, a password or sign-in that didn't work."),
            ],
            Some("Each family has its own sound, from Chime. A sound always comes with something on the screen, and turning a family off never hides that.".to_owned()),
        ),
        muted("Sunday stays quiet at startup and on the powerwash screen, when you switch sessions, and while a session reconnects.".to_owned()),
    ]
}

/// How soon the device locks: one row for each of the guard's choices, the one chosen ticked.
fn lock<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    let rows = Group::LockTimes.items().iter().map(|item| {
        let Item::LockAfter(seconds) = *item else { unreachable!("the group has only times") };
        let tick = (v.model.lock.after == Some(seconds)).then(|| icon(Icon::Check, SMALL_ICON, PALETTE.accent));
        let trail = row![].push(tick);
        setting(v, Group::LockTimes, *item, None, words(settings::duration(seconds), None), trail.into())
    });
    vec![group(
        "Lock after nobody has used it for",
        rows.collect(),
        Some("The screen locks itself when nobody has used the keyboard or the touchpad for this long. A key that has signed in here unlocks it.".to_owned()),
    )]
}

/// A row that only says something.
fn fact<'a>(title: &'a str, about: Element<'a, Message>, tall: bool) -> Element<'a, Message> {
    let content = if tall { column![styled(title, ts::BODY_STRONG), about].into() } else { Element::from(row![styled(title, ts::BODY_STRONG), space().width(Length::Fill), about].align_y(Alignment::Center)) };
    let least = if tall { size::ROW_HEIGHT_TALL } else { size::ROW_HEIGHT };
    let above = if tall { sp::S3 } else { 0.0 };
    container(row![container(content).width(Length::Fill), space().height(least - 2.0 * above)].align_y(Alignment::Center)).padding([above, sp::S4]).width(Length::Fill).into()
}

fn read<'a>(value: &'a Result<String, String>) -> Element<'a, Message> {
    match value {
        Ok(value) => caption(value.as_str()),
        Err(why) => styled(format!("Sunday can't read it: {why}"), ts::CAPTION).color(PALETTE.status_error).into(),
    }
}

fn about<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    let a = v.about;
    vec![
        group(
            "This device",
            vec![
                fact("Version", caption(format!("Sunday {}", a.version)), false),
                fact("Name", read(&a.name), false),
                fact("Hardware", read(&a.hardware), false),
            ],
            None,
        ),
        group(
            "Licences",
            vec![
                fact("Sunday", caption("Sunday's own programs and files are under the MIT License."), true),
                fact("Atkinson Hyperlegible", caption("The fonts Sunday's screens use are under the SIL Open Font License 1.1."), true),
                fact("DejaVu Sans Mono", caption("Terminals draw with it what Atkinson Hyperlegible Mono has no shape for. It is under Bitstream Vera's licence, and DejaVu's changes are in the public domain."), true),
                fact("Terminus", caption("The console font is built into the kernel and under its GPL-2.0. Terminus itself is under the SIL Open Font License 1.1."), true),
                fact("Everything else", caption("Every other part of this image is under its own licence. Each release of Sunday publishes all of them, with the sources."), true),
            ],
            None,
        ),
    ]
}

fn caption<'a>(words: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, Message> {
    styled(words, ts::CAPTION).color(PALETTE.ink_muted).into()
}
