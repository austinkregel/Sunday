//! `sunday-ui terminal`: the window of a session, and what the session is from then on.
//! `sunday-ui connect` has opened the terminal and given its place to Cage, with this inside
//! (session/connect.rs).

use std::cell::Cell;
use std::os::fd::RawFd;
use std::thread;
use std::time::{Duration, Instant};

use iced::advanced::clipboard::Kind;
use iced::futures::channel::mpsc::{UnboundedReceiver, unbounded};
use iced::widget::{column, container, row, stack};
use iced::{Alignment, Element, Subscription, Task, clipboard};

use crate::account::Access;
use crate::icons::{Icon, icon};
use crate::session::connect::{HOME_VAR, REPORT_VAR};
use crate::session::control::{self, Control};
use crate::session::link::{Mailbox, Sender, mailbox};
use crate::session::{Open, Report, State};
use crate::style::tokens::{size, space as sp, text_style as ts};
use crate::style::{self, PALETTE, kbd, styled};
use crate::widgets::{self, Mark};
use crate::threads::AbortOnPanic;
use sunday_kit::battery;
use sunday_kit::terminal::{self, Happening, Look, Screen, Shared, Size, Wish};

/// What the Esc key types.
const ESC: &str = "\x1b";
/// How long the screen lights up for the bell.
const FLASH: Duration = Duration::from_millis(120);

#[derive(Debug, Clone)]
enum Message {
    Happened(Happening),
    Type(String),
    Size(Size),
    FlashOver,
    Battery(battery::News),
    CloseBattery,
}

struct Session {
    terminal: Shared,
    wishes: Sender<Wish>,
    name: String,
    state: State,
    flash: bool,
    scale: f32,
    battery: battery::Shown,
}

pub fn run(access: Access) -> iced::Result {
    let report: Report = serde_json::from_str(&crate::required(REPORT_VAR)).unwrap_or_else(|e| panic!("{REPORT_VAR}: {e}"));
    // Both come from the program before this one, as they are.
    let listener = control::socket();
    let home = std::env::var(HOME_VAR).ok().map(|fd| {
        let fd: RawFd = fd.parse().unwrap_or_else(|e| panic!("{HOME_VAR}={fd:?}: {e}"));
        control::take(fd).into()
    });

    let (happenings, happened) = unbounded();
    let terminal = Shared::new(happenings, Look::sunday());
    let (wishes, mailbox) = mailbox();
    let scale = crate::scale();
    let session = Session {
        terminal: terminal.clone(),
        wishes: wishes.clone(),
        name: report.open.name().to_owned(),
        state: report.state.clone(),
        flash: false,
        scale,
        battery: battery::Shown::default(),
    };
    let control = Control::start(listener, home, report, move |order| wishes.send(Wish::from(order)));
    thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            follow(&access, &control, &mailbox, &terminal);
            terminal.tell(Happening::Over);
        })
        .expect("cannot start the session's thread");

    let start = Cell::new(Some((session, happened)));
    iced::application(move || begin(&start), update, view)
        .title(|session: &Session| session.name.clone())
        .subscription(|_: &Session| Subscription::run(battery::start).map(Message::Battery))
        .theme(|_: &Session| style::theme())
        .scale_factor(move |_| scale)
        .settings(style::settings())
        .window(style::window("sunday-ui"))
        .run()
}

fn begin(start: &Cell<Option<(Session, UnboundedReceiver<Happening>)>>) -> (Session, Task<Message>) {
    let (session, happened) = start.take().expect("a program begins once");
    (session, Task::run(happened, Message::Happened))
}

/// Stays with the terminal to its end, and then until the person has seen that.
fn follow(access: &Access, control: &Control, mailbox: &Mailbox<Wish>, terminal: &Shared) {
    let Open::Terminal(open) = control.now().open else { panic!("this program is for terminals") };
    let id = open.resume.clone().expect("the terminal was opened before this");
    // The state is told to Home, and to the window.
    let state = terminal::follow(access, &open.place(), id, mailbox, terminal, control);
    if matches!(state, terminal::State::Ended { .. }) {
        while !matches!(mailbox.wait(Instant::now() + Duration::from_secs(3600)), Some(Wish::End | Wish::LetGo)) {}
        control.state(State::Finished);
    }
}

fn update(session: &mut Session, message: Message) -> Task<Message> {
    match message {
        Message::Happened(Happening::Changed) => session.terminal.noticed(),
        Message::Happened(Happening::Bell) if !session.flash => {
            session.flash = true;
            return Task::future(async {
                async_io::Timer::after(FLASH).await;
                Message::FlashOver
            });
        }
        Message::Happened(Happening::Bell) => {}
        Message::Happened(Happening::Copied(Kind::Standard, text)) => return clipboard::write(text),
        Message::Happened(Happening::Copied(Kind::Primary, text)) => return clipboard::write_primary(text),
        Message::Happened(Happening::State(state)) => session.state = state.into(),
        // It was opened before this, and Home is told by the session's own thread.
        Message::Happened(Happening::Opened(_) | Happening::Gone) => {}
        Message::Happened(Happening::Over) => return iced::exit(),
        Message::FlashOver => session.flash = false,
        Message::Battery(news) => session.battery.hear(news.notice),
        Message::CloseBattery => session.battery.close(),
        // The terminal is over, and the notice says what Enter does.
        Message::Type(text) if matches!(session.state, State::Ended { .. }) => {
            if text == "\r" {
                session.wishes.send(Wish::LetGo);
            }
        }
        Message::Type(text) => {
            // The machine gets the key as well: it is the terminal's, whatever lies over it.
            if text == ESC {
                session.battery.close();
            }
            session.wishes.send(Wish::Type(text));
        }
        Message::Size(Size { cols, rows }) => session.wishes.send(Wish::Size { cols, rows }),
    }
    Task::none()
}

fn view(session: &Session) -> Element<'_, Message> {
    let screen = Screen {
        terminal: &session.terminal,
        scale: session.scale,
        flash: session.flash,
        focused: true,
        on_focus: None,
        reserved: None,
        on_scroll: None,
        on_menu: None,
        on_type: Message::Type,
        on_size: Message::Size,
    };
    // An empty battery ends every session, so it comes first.
    let battery = session.battery.notice().map(|notice| battery::view(notice, Some(Message::CloseBattery)));
    let notices: Vec<_> = battery.into_iter().chain(notice(session)).collect();
    let notices = (!notices.is_empty()).then(|| widgets::notices(0.0, notices));
    stack![screen].extend(notices).into()
}

/// What a person needs to know over the terminal, in the form of BatteryNotice.
fn notice(session: &Session) -> Option<Element<'_, Message>> {
    let p = PALETTE;
    let name = &session.name;
    let muted = |words| styled(words, ts::BODY).color(p.ink_muted);
    let connecting = || container(widgets::mark(Mark::Connecting)).center(size::ICON_SIZE).into();
    let alert = |color| icon(Icon::Alert, size::ICON_SIZE, color).into();
    let (mark, strong, more): (Element<'_, Message>, _, Element<'_, Message>) = match &session.state {
        State::Connecting | State::Connected | State::Finished | State::Failed { .. } => return None,
        State::Reconnecting { why, .. } => {
            log::debug!("{why}");
            let more = column![muted("What runs there goes on. Nothing you type now is sent.")];
            (connecting(), format!("Reconnecting to {name}…"), more.into())
        }
        State::SignedOut { .. } => {
            let way = row![muted("Press"), kbd("Ctrl", false), muted("+"), kbd("Alt", false), muted("+"), kbd("F1", false), muted("for Home.")];
            let more = column![way.spacing(sp::S1).align_y(Alignment::Center), muted("What runs there goes on.")];
            (alert(p.ink), "Sign in again to go on.".to_owned(), more.into())
        }
        State::Ended { why } => {
            let way = row![muted("Press"), kbd("Enter", false), muted("to go back to Home.")];
            (alert(p.status_error), format!("Ended: {why}"), way.spacing(sp::S1).align_y(Alignment::Center).into())
        }
    };
    Some(widgets::notice(mark, strong, more, None))
}
