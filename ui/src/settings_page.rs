//! The Settings pages (canvas components Settings, AppearanceSetting and SoundSetting): one
//! column of groups of rows under the top bar, and the PowerwashDialog. The design has no Time
//! zone, Bluetooth, Lock, Updates, Reporting or Diagnostics report row and no About page; they are made like the rest.
//!
//! Left out until something backs it: Theme (Sunday is drawn dark only).

use iced::widget::{Svg, column, container, row, space};
use iced::{Alignment, Element, Length};

use crate::Message;
use crate::battery::News;
use crate::bluetooth::{Act, Pad};
use crate::clock::Clock;
use crate::cues::Family;
use crate::home;
use crate::icons::{Icon, icon};
use crate::model::{Control, Model};
use crate::panel::TITLE;
use crate::reporting;
use crate::install::{self, Installing};
use crate::settings::{self, About, Group, Item, Open, Page, Question, Report};
use sunday_kit::environment::Source;
use crate::style::tokens::{radius, size, space as sp, text_style as ts};
use crate::style::{PALETTE, filled, styled};
use crate::topbar;
use crate::updates;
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
        Page::Bluetooth => ("Bluetooth", bluetooth(&v)),
        Page::AddPad => ("Add a gamepad", add_pad(&v)),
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

/// The question before signing out, changing the server, or a powerwash (Dialog).
fn ask<'a>(v: &View<'a>, question: Question) -> Element<'a, Message> {
    let model = v.model;
    let press = |label, kind, control| widgets::push(label, kind, model.focus == Some(control), Message::Press(control));
    let unsaved = model.desk.tiles().any(|(_, tile)| !tile.unsaved.is_empty()).then(|| "Changes in Rebase that aren't saved are lost.".to_owned());
    if question == Question::Powerwash {
        return powerwash(v, unsaved);
    }
    if question == Question::Install {
        return install_dialog(v);
    }
    let sessions = match model.desk.running() {
        0 => None,
        1 => Some("Your open session will close.".to_owned()),
        n => Some(format!("Your {n} open sessions will close.")),
    };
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
        Question::Powerwash | Question::Install => unreachable!("asked above"),
    };
    // It is the device that is registered, and not the person.
    let reports = match question {
        Question::SignOut if model.reporting.on => Some("This device goes on reporting to your server. Settings turns that off, before you sign out.".to_owned()),
        Question::ChangeServer if model.reporting.on => Some("This device reports to the new server once you have signed in there, and to this one until then.".to_owned()),
        _ => None,
    };
    let body = sessions.into_iter().chain(unsaved).chain([last.to_owned()]).chain(reports).collect();
    widgets::dialog(title.to_owned(), body, vec![press("Cancel", Kind::Secondary, Control::Cancel), press(main, Kind::Primary, Control::Confirm)])
}

/// The PowerwashDialog, in the design's words.
fn powerwash<'a>(v: &View<'a>, unsaved: Option<String>) -> Element<'a, Message> {
    let model = v.model;
    let closes = match model.desk.running() {
        0 => None,
        1 => Some("Your open session will close when Sunday restarts.".to_owned()),
        n => Some(format!("Your {n} open sessions will close when Sunday restarts.")),
    };
    let ask = vec![
        ("Sunday will restart. Before it starts again, a text screen will ask someone at this keyboard to type ".to_owned(), false),
        ("powerwash".to_owned(), true),
        (".".to_owned(), false),
    ];
    let mut body = vec![
        widgets::sentence(ask),
        styled("Nothing is erased unless that word is typed there. If no one types it within 60 seconds, Sunday starts normally.", ts::BODY).into(),
    ];
    body.extend(closes.into_iter().chain(unsaved).map(muted_line));
    let cancel = widgets::push("Cancel", Kind::Secondary, model.focus == Some(Control::Cancel), Message::Press(Control::Cancel));
    let restart = widgets::push_icon(Icon::Restart, "Restart and ask", Kind::Danger, model.focus == Some(Control::Confirm), Some(Message::Press(Control::Confirm)));
    widgets::dialog_of("Restart to powerwash?".to_owned(), body, vec![cancel, restart])
}

/// Before the internal disk is erased: what is lost, and the word to type.
fn install_dialog<'a>(v: &View<'a>) -> Element<'a, Message> {
    let model = v.model;
    let disk = match &model.install.target {
        Ok(disk) => disk.described(),
        Err(_) => unreachable!("only asked with a disk to install on"),
    };
    let body = vec![
        styled(format!("Everything on {disk} is erased: the system on it now, and all its files. Sunday on the USB stick stays as it is."), ts::BODY).into(),
        widgets::sentence(vec![
            ("Once it is done, take out the USB stick and restart. You sign in again there. To go on, type ".to_owned(), false),
            (install::WORD.to_owned(), true),
            (".".to_owned(), false),
        ]),
        widgets::field(
            widgets::Field {
                id: "install-word",
                label: "Type the word to confirm".into(),
                value: &v.open.typed,
                help: None,
                error: None,
                focused: model.focus == Some(Control::Field),
                locked: false,
                secret: None,
            },
            Message::Typed,
            Message::Press(Control::Confirm),
        ),
    ];
    let cancel = widgets::push("Cancel", Kind::Secondary, model.focus == Some(Control::Cancel), Message::Press(Control::Cancel));
    let ready = install::confirmed(&v.open.typed).then_some(Message::Press(Control::Confirm));
    let erase = widgets::push_icon(Icon::Alert, "Erase and install", Kind::Danger, model.focus == Some(Control::Confirm), ready);
    widgets::dialog_of("Install Sunday on this computer?".to_owned(), body, vec![cancel, erase])
}

/// A line of a dialog in caption text, as the design has the sessions that close.
fn muted_line<'a>(words: String) -> Element<'a, Message> {
    styled(words, ts::CAPTION).color(PALETTE.ink_muted).into()
}

fn hints<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    if v.open.asking.is_some() {
        return vec![widgets::hint("Tab", "Move"), widgets::hint("Esc", "Cancel")];
    }
    let back = widgets::hint("Esc", if v.open.page == Page::Main { "Close" } else { "Back" });
    let up_down = || row![widgets::hint("↑", ""), widgets::hint("↓", "Move")].into();
    let group = match v.model.focus {
        Some(Control::Rows(group)) => group,
        _ if matches!(v.open.page, Page::About | Page::AddPad) => return vec![back],
        _ => return vec![widgets::hint("Tab", "Move"), back],
    };
    let tab = widgets::hint("Tab", "Next group");
    let there = v.model.there();
    match v.open.item(group, there) {
        Item::Volume => vec![row![widgets::hint("←", ""), widgets::hint("→", "Volume")].into(), tab, back],
        Item::Family(_) if v.open.beside => vec![widgets::hint("Enter", "Play"), widgets::hint("←", "Switch"), tab, back],
        Item::Family(_) => vec![up_down(), widgets::hint("Space", "Switch"), widgets::hint("→", "Play"), tab, back],
        Item::Pad(_) if v.open.beside => vec![widgets::hint("Enter", "Forget"), widgets::hint("←", "Connect"), tab, back],
        Item::Pad(at) => {
            let does = if v.model.pads.paired()[at].connected { "Disconnect" } else { "Connect" };
            vec![up_down(), widgets::hint("Enter", does), widgets::hint("→", "Forget"), tab, back]
        }
        Item::Found(_) => vec![up_down(), widgets::hint("Enter", "Pair"), back],
        Item::Reporting => vec![up_down(), widgets::hint("Space", "Switch"), tab, back],
        Item::BluetoothOn => vec![widgets::hint("Space", "Switch"), tab, back],
        Item::ShowDate | Item::Hours24 => vec![up_down(), widgets::hint("Space", "Switch"), tab, back],
        Item::LockAfter(_) | Item::SleepAfter(_) => vec![up_down(), widgets::hint("Enter", "Choose"), tab, back],
        Item::Report if v.model.report.is_going_on() => vec![up_down(), tab, back],
        Item::Report if v.open.beside => vec![widgets::hint("Enter", "Send a report"), widgets::hint("←", "Save"), tab, back],
        Item::Report => vec![up_down(), widgets::hint("Enter", "Save a report"), widgets::hint("→", "Send"), tab, back],
        Item::Update => match v.model.updates.now() {
            updates::Now::Running(_) => vec![up_down(), tab, back],
            updates::Now::Waiting(_) => vec![up_down(), widgets::hint("Enter", "Restart"), tab, back],
            _ => vec![up_down(), widgets::hint("Enter", "Check now"), tab, back],
        },
        Item::Powerwash => vec![up_down(), widgets::hint("Enter", "Request powerwash"), tab, back],
        Item::Install => match (&v.model.install.target, &v.model.install.now) {
            (Err(_), _) | (_, Installing::Running) => vec![up_down(), tab, back],
            (_, Installing::None) => vec![up_down(), widgets::hint("Enter", "Install"), tab, back],
            (_, Installing::Failed(_)) => vec![up_down(), widgets::hint("Enter", "Try again"), tab, back],
            (_, Installing::Done) => vec![up_down(), widgets::hint("Enter", "Restart"), tab, back],
        },
        _ if group.items(there).len() > 1 => vec![up_down(), widgets::hint("Enter", "Open"), tab, back],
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
    let there = v.model.there();
    let rows = group.items(there);
    let at = rows.iter().position(|i| *i == item).expect("the row is in its group");
    let here = v.model.focus == Some(Control::Rows(group)) && v.open.item(group, there) == item;
    let tall = !matches!(item, Item::Wifi | Item::Sound | Item::Bluetooth | Item::AddPad | Item::Lock | Item::TimeZone | Item::About | Item::LockAfter(_) | Item::SleepAfter(_));
    let content = row![].push(lead).push(words).push(trail).spacing(sp::S4).align_y(Alignment::Center);
    let height = if tall { size::ROW_HEIGHT_TALL } else { size::ROW_HEIGHT };
    // The keyboard is on the second button in the row, not on the row.
    let second = match item {
        Item::Family(_) | Item::Pad(_) => true,
        Item::Report => !v.model.report.is_going_on(),
        _ => false,
    };
    let ringed = here && !(v.open.beside && second);
    widgets::setting_row(content, height, widgets::row_corners(at, rows.len()), ringed, Some(Message::Row(item)))
}

fn main<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    let model = v.model;
    let mut groups = Vec::new();
    if v.open.page.groups(model.there()).contains(&Group::Network) {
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
            setting(v, Group::Device, Item::Bluetooth, None, words("Bluetooth".to_owned(), None), opens(bluetooth_now(v))),
            setting(v, Group::Device, Item::Lock, None, words("Lock".to_owned(), None), opens(match model.lock.after {
                Some(seconds) => format!("After {}", settings::duration(seconds)),
                None => "The guard hasn't said yet".to_owned(),
            })),
            setting(v, Group::Device, Item::TimeZone, None, words("Time zone".to_owned(), None), opens(v.clock.place())),
            update(v),
            reporting(v),
            report(v),
            install_row(v),
            setting(
                v,
                Group::Device,
                Item::Powerwash,
                None,
                words(
                    "Powerwash".to_owned(),
                    Some("Erase everything stored on this device and start fresh. Your machines are not affected. You confirm at the keyboard after a restart."),
                ),
                widgets::push("Request powerwash…", Kind::Danger, false, Message::Row(Item::Powerwash)),
            ),
            setting(v, Group::Device, Item::About, None, words("About this device".to_owned(), None), opens(format!("Sunday {}{name}", v.about.version))),
        ],
        None,
    ));
    groups
}

/// Looking for a newer Sunday, how far that has got, and starting it.
fn update<'a>(v: &View<'a>) -> Element<'a, Message> {
    use updates::Now;
    let here = &v.about.version;
    let check = || widgets::push("Check now", Kind::Secondary, false, Message::Row(Item::Update));
    let (about, trail): (Element<'a, Message>, Element<'a, Message>) = match v.model.updates.now() {
        Now::Unchecked => (muted_line(format!("This device has Sunday {here}. It looks for a newer version once a day.")), check()),
        Now::Running("") => (muted_line("Looking for a newer version…".to_owned()), widgets::working("Checking…")),
        Now::Running(does) => (muted_line(does.to_owned()), widgets::working("Updating…")),
        Now::Waiting(version) => (
            muted_line(format!("Sunday {version} is downloaded. It starts when this device restarts.")),
            widgets::push_icon(Icon::Restart, "Restart", Kind::Primary, false, Some(Message::Row(Item::Update))),
        ),
        Now::Failed(why) => (widgets::alert(why, ts::CAPTION), check()),
        Now::Broken(version) => (widgets::alert(format!("Sunday {version} didn't start, so this device went back to {here}. A newer version will replace it."), ts::CAPTION), check()),
        Now::Newest(at) => (muted_line(format!("Sunday {here} is the newest version. Checked at {}.", v.clock.time(at))), check()),
    };
    let words = column![styled("Updates", ts::BODY_STRONG), about].width(Length::Fill);
    setting(v, Group::Device, Item::Update, None, words.into(), trail)
}

/// Whether the device reports to the server, and how far that has got.
fn reporting<'a>(v: &View<'a>) -> Element<'a, Message> {
    use reporting::Now;
    let (server, _) = v.model.server.as_ref().expect("somebody who has signed in did so on a server");
    let host = server.host();
    let about = match v.model.reporting.now() {
        Now::Off => muted_line("Sends battery, temperatures and use to your server.".to_owned()),
        Now::SettingUp => muted_line(format!("Setting it up with {host}…")),
        Now::Waiting { name, check } => {
            muted_line(format!("Waiting for approval. An administrator of {host} approves {name}, if its check number there is {check} too."))
        }
        Now::On { name } => muted_line(format!("Sends battery, temperatures and use to your server, as {name}.")),
        Now::Revoked { name } => widgets::alert(format!("An administrator of {host} has revoked {name}. Only they can approve it again."), ts::CAPTION),
        Now::OldServer => muted_line("Your server needs a newer compute-agent-server for this. Sunday tries again when it starts, and when you sign in.".to_owned()),
        Now::Failed(why) => widgets::alert(format!("Reporting doesn't work: {why}."), ts::CAPTION),
    };
    let words = column![styled("Reporting", ts::BODY_STRONG), about].width(Length::Fill);
    setting(v, Group::Device, Item::Reporting, None, words.into(), widgets::switch(v.model.reporting.on))
}

/// Saving a diagnostics report onto the SUNDAY partition or sending it to the server, and how the
/// last one went.
fn report<'a>(v: &View<'a>) -> Element<'a, Message> {
    let about: Element<'a, Message> = match &v.model.report {
        Report::None => muted_line("This device's full logs and hardware. Save it onto the SUNDAY partition, or send it to your server.".to_owned()),
        Report::Saving => muted_line("Writing it onto the SUNDAY partition…".to_owned()),
        Report::Saved(at) => muted_line(format!("Saved at {} onto the SUNDAY partition, as a sunday-report file.", v.clock.time(*at))),
        Report::Collecting => muted_line("Writing it…".to_owned()),
        Report::Sending => muted_line("Sending it to your server…".to_owned()),
        Report::Sent { at, name } => muted_line(format!("Sent to your server at {}, as {name}.", v.clock.time(*at))),
        Report::Failed(why) => widgets::alert(why, ts::CAPTION),
    };
    let trail = match v.model.report {
        Report::Saving => widgets::working("Saving…"),
        Report::Collecting | Report::Sending => widgets::working("Sending…"),
        _ => {
            let beside = v.model.focus == Some(Control::Rows(Group::Device)) && v.open.item(Group::Device, v.model.there()) == Item::Report && v.open.beside;
            let save = widgets::push("Save report", Kind::Secondary, false, Message::Row(Item::Report));
            row![save, widgets::push("Send report", Kind::Secondary, beside, Message::SendReport)].spacing(sp::S3).into()
        }
    };
    let words = column![styled("Diagnostics report", ts::BODY_STRONG), about].width(Length::Fill);
    setting(v, Group::Device, Item::Report, None, words.into(), trail)
}

/// Installing onto this computer's disk: where to, or why not, and how far it has got.
fn install_row<'a>(v: &View<'a>) -> Element<'a, Message> {
    let install = &v.model.install;
    let (about, trail): (Element<'a, Message>, Element<'a, Message>) = match (&install.target, &install.now) {
        (Err(why), _) => (muted_line(why.clone()), space().into()),
        (Ok(disk), Installing::None) => (
            muted_line(format!("Erase {} and put Sunday on it, to start without the USB stick.", disk.described())),
            widgets::push("Install…", Kind::Danger, false, Message::Row(Item::Install)),
        ),
        (Ok(disk), Installing::Running) => (muted_line(format!("Copying Sunday onto {}…", disk.described())), widgets::working("Installing…")),
        (Ok(disk), Installing::Done) => (
            muted_line(format!("Sunday is on {}. Take out the USB stick, then restart.", disk.described())),
            widgets::push_icon(Icon::Restart, "Restart", Kind::Primary, false, Some(Message::Row(Item::Install))),
        ),
        (Ok(_), Installing::Failed(why)) => (
            widgets::alert(why, ts::CAPTION),
            widgets::push("Try again…", Kind::Danger, false, Message::Row(Item::Install)),
        ),
    };
    let words = column![styled("Install on this computer", ts::BODY_STRONG), about].width(Length::Fill);
    setting(v, Group::Device, Item::Install, None, words.into(), trail)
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
        let play = v.model.focus == Some(Control::Rows(Group::Families)) && v.open.item(Group::Families, v.model.there()) == item && v.open.beside;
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

/// Bluetooth on the row that opens its page.
fn bluetooth_now(v: &View<'_>) -> String {
    let pads = &v.model.pads;
    if pads.adapter().is_err() {
        return "Not available".to_owned();
    }
    match pads.paired().iter().filter(|pad| pad.connected).count() {
        _ if !pads.on => "Off".to_owned(),
        0 => "On".to_owned(),
        1 => "1 gamepad connected".to_owned(),
        n => format!("{n} gamepads connected"),
    }
}

/// What went wrong with Bluetooth, over the rows it is about.
fn problem<'a>(v: &View<'a>) -> Option<Element<'a, Message>> {
    v.model.pads.problem().map(|why| container(widgets::alert(why, ts::BODY)).padding([0.0, sp::S4]).into())
}

/// Bluetooth's switch, the paired gamepads, and adding one.
fn bluetooth<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    let pads = &v.model.pads;
    if let Err(why) = pads.adapter() {
        return vec![container(widgets::alert(why, ts::BODY)).padding([0.0, sp::S4]).into()];
    }
    let about = "For gamepads, to play what a machine streams. Keyboards and headphones aren't supported.";
    let switch = setting(v, Group::Bluetooth, Item::BluetoothOn, None, words("Bluetooth".to_owned(), Some(about)), widgets::switch(pads.on));
    let mut groups: Vec<_> = problem(v).into_iter().chain([group("This device", vec![switch], None)]).collect();
    if pads.is_on() {
        let add = setting(v, Group::Pads, Item::AddPad, None, words("Add a gamepad…".to_owned(), None), icon(Icon::Chevron, SMALL_ICON, PALETTE.ink_muted).into());
        let rows = pads.paired().iter().enumerate().map(|(at, pad)| paired(v, at, pad)).chain([add]).collect();
        let caption = "They stay with this device, whoever signs in. A paired gamepad connects by itself when you press its PS or Xbox button.";
        groups.push(group("Gamepads", rows, Some(caption.to_owned())));
    }
    groups
}

fn paired<'a>(v: &View<'a>, at: usize, pad: &'a Pad) -> Element<'a, Message> {
    let item = Item::Pad(at);
    let trail = match v.model.pads.doing(&pad.id) {
        Some(Act::Forget) => widgets::working("Forgetting…"),
        Some(Act::Disconnect) => widgets::working("Disconnecting…"),
        Some(Act::Pair | Act::Connect) => widgets::working("Connecting…"),
        None => {
            let beside = v.model.focus == Some(Control::Rows(Group::Pads)) && v.open.item(Group::Pads, v.model.there()) == item && v.open.beside;
            let connect = widgets::push(if pad.connected { "Disconnect" } else { "Connect" }, Kind::Secondary, false, Message::Row(item));
            row![connect, widgets::push("Forget", Kind::Secondary, beside, Message::ForgetPad(at))].spacing(sp::S3).into()
        }
    };
    let about = if pad.connected { "Connected" } else { "Not connected" };
    setting(v, Group::Pads, item, Some(icon(Icon::Game, size::ICON_SIZE, PALETTE.ink)), words(pad.name.clone(), Some(about)), trail)
}

/// Gamepads nearby in pairing mode, and how to get one there.
fn add_pad<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    let pads = &v.model.pads;
    if !pads.is_on() {
        let why = pads.adapter().err().unwrap_or("Bluetooth is off.");
        return vec![container(widgets::alert(why, ts::BODY)).padding([0.0, sp::S4]).into()];
    }
    let how = group(
        "Put the gamepad in pairing mode",
        vec![
            fact("PlayStation", caption("Hold Share (or Create) and the PS button until the light flashes quickly."), true),
            fact("Xbox", caption("Hold the small pair button on its top edge until the Xbox button flashes quickly."), true),
        ],
        Some("This device doesn't lock itself while it looks, for 5 minutes at most.".to_owned()),
    );
    let looking = || container(widgets::working("Looking for gamepads…")).padding([0.0, sp::S4]);
    let nearby = if pads.found().is_empty() {
        group("Nearby", vec![looking().center_y(size::ROW_HEIGHT_TALL).into()], None)
    } else {
        let rows = pads.found().iter().enumerate().map(|(at, pad)| {
            let trail = match pads.doing(&pad.id) {
                Some(_) => widgets::working("Pairing…"),
                None => widgets::push("Pair", Kind::Secondary, false, Message::Row(Item::Found(at))),
            };
            setting(v, Group::Found, Item::Found(at), Some(icon(Icon::Game, size::ICON_SIZE, PALETTE.ink)), words(pad.name.clone(), Some(&pad.address)), trail)
        });
        column![group("Nearby", rows.collect(), None), looking()].spacing(sp::S2).into()
    };
    [how].into_iter().chain(problem(v)).chain([nearby]).collect()
}

/// How soon the device locks, and how soon it sleeps by itself: one row for each of the guard's
/// choices, the one chosen ticked.
fn lock<'a>(v: &View<'a>) -> Vec<Element<'a, Message>> {
    let rows = Group::LockTimes.items(v.model.there()).into_iter().map(|item| {
        let Item::LockAfter(seconds) = item else { unreachable!("the group has only times") };
        let tick = (v.model.lock.after == Some(seconds)).then(|| icon(Icon::Check, SMALL_ICON, PALETTE.accent));
        let trail = row![].push(tick);
        setting(v, Group::LockTimes, item, None, words(settings::duration(seconds), None), trail.into())
    });
    let locks = group(
        "Lock after nobody has used it for",
        rows.collect(),
        Some("The screen locks itself when nobody has used the keyboard or the touchpad for this long. A key that has signed in here unlocks it.".to_owned()),
    );
    let rows = Group::SleepTimes.items(v.model.there()).into_iter().map(|item| {
        let Item::SleepAfter(after) = item else { unreachable!("the group has only times") };
        let tick = (v.model.lock.sleeps == Some(after)).then(|| icon(Icon::Check, SMALL_ICON, PALETTE.accent));
        let trail = row![].push(tick);
        let title = after.map_or_else(|| "Never".to_owned(), settings::duration);
        setting(v, Group::SleepTimes, item, None, words(title, None), trail.into())
    });
    let sleeps = group(
        "Sleep on battery after",
        rows.collect(),
        Some("Locked or with nobody signed in, this device goes to sleep when nobody has used it for this long. It stays awake on the charger, and while it updates, installs, writes a report or pairs.".to_owned()),
    );
    vec![locks, sleeps]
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
