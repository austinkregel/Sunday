//! sunday-ui: Sunday's own screens, drawn full screen under the Cage compositor.
//!
//!   sunday-ui                 Home, and the screens before it.
//!   sunday-ui connect <slot>  a session, until there is something to show; then Cage takes
//!                             its place, with the next one inside (session/connect.rs).
//!   sunday-ui terminal        a session's window (terminal/mod.rs).
//!
//! The two parts of a session are started by systemd and by each other, not by hand.
//!
//! Environment:
//!   SUNDAY_SERVER_URL
//!                    required; the compute-agent-server to sign in to, an https://
//!                    address with nothing after the host.
//!   STATE_DIRECTORY  required; where the email and the session are kept (systemd
//!                    sets it from StateDirectory=).
//!   SUNDAY_RUN       required; the directory with the sessions' sockets (/run).
//!   SUNDAY_UI_SCALE  required; logical-to-physical scale (1.5 on the Framework 13's
//!                    2256x1504 panel, which makes the design's 1504x1003 artboards).
//!   RUST_LOG         log filter for env_logger (for example `info`).
//!
//! Exactly one renderer is built in: `gpu` (wgpu; the device) or `software`
//! (tiny-skia; a development display without a usable GPU).

#[cfg(not(any(feature = "gpu", feature = "software")))]
compile_error!("build with exactly one renderer: --features gpu or --features software");
#[cfg(all(feature = "gpu", feature = "software"))]
compile_error!("build with exactly one renderer, not both: gpu and software are exclusive");

mod account;
mod battery;
mod caps_lock;
mod clock;
mod desk;
#[cfg(test)]
mod fake_iwd;
mod home;
mod icons;
mod join;
mod key;
mod model;
mod networks;
mod panel;
mod server;
mod session;
mod sessions;
mod signin;
mod style;
mod terminal;
#[cfg(test)]
mod testing;
mod topbar;
mod widgets;
mod wifi;
mod worker;

use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::keyboard::{self, key::Named};
use iced::widget::operation::{self, RelativeOffset};
use iced::widget::column;
use iced::{Element, Event, Subscription, Task, event, mouse, time, window};

use account::Account;
use battery::{Battery, Reading};
use clock::Clock;
use desk::Towards;
use join::{Row, Screen};
use model::{Control, Model, Now, Phase, Press};
use server::Server;
use session::remote::Access;
use style::tokens::text_style;

const SCALE_VAR: &str = "SUNDAY_UI_SCALE";
const SERVER_VAR: &str = "SUNDAY_SERVER_URL";
const STATE_VAR: &str = "STATE_DIRECTORY";

const NETWORK_INTERFACES: &str = "/sys/class/net";
const LIGHTS: &str = "/sys/class/leds";

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    Worker(worker::Event),
    Wifi(wifi::Event),
    Sessions(sessions::Event),
    /// The text field changed.
    Typed(String),
    Press(Control),
    /// The same, in one of Home's lists.
    PressIn(Press),
    /// A row in the list of networks was clicked.
    Choose(Row),
    /// Tab, or Shift+Tab.
    Move { back: bool },
    /// Enter or Space.
    Activate,
    /// An arrow key, Home or End.
    Step(Towards),
    /// Text that no field took.
    Letters(String),
    Delete,
    /// Esc.
    Back,
    /// Caps Lock.
    CapsLock,
    Clicked,
    /// After a click, whether it was in the text field.
    InField(bool),
}

struct State {
    setup: worker::Setup,
    model: Model,
    now: Now,
    clock: Clock,
    clock_label: String,
    battery: Option<(Battery, Reading)>,
    caps_lock: bool,
}

impl State {
    fn new() -> State {
        let setup = setup();
        log::info!("server {}", setup.server.origin());
        let now = Now::read();
        let clock = Clock::system();
        let clock_label = clock.label(now.calendar);
        let battery = Battery::find().map(|b| {
            let r = b.read();
            (b, r)
        });
        match &battery {
            Some((_, r)) => log::info!("battery: {}% {:?}", r.percent, r.charge),
            None => log::info!("no system battery; the top bar leaves the battery item out"),
        }
        let caps_lock = caps_lock::is_on(Path::new(LIGHTS));
        let mut model = Model::new();
        model.set_cable(wifi::cable_connected(Path::new(NETWORK_INTERFACES)), now);
        State { setup, model, now, clock, clock_label, battery, caps_lock }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.now = Now::read();
        let focus = (self.model.focus, self.model.field());
        // The keys that can move to a row out of view. A click is on one in view.
        let by_key = matches!(message, Message::Step(_) | Message::Back | Message::Activate | Message::Letters(_) | Message::Move { .. });
        match message {
            Message::Tick => {
                self.clock_label = self.clock.label(self.now.calendar);
                if let Some((b, r)) = &mut self.battery {
                    *r = b.read();
                }
                self.caps_lock = caps_lock::is_on(Path::new(LIGHTS));
                self.model.set_cable(wifi::cable_connected(Path::new(NETWORK_INTERFACES)), self.now);
            }
            Message::Worker(event) => self.model.hear(event, self.now),
            Message::Wifi(event) => self.model.hear_wifi(event, self.now),
            Message::Sessions(event) => self.model.hear_sessions(event, self.now),
            Message::Typed(text) => self.model.typed(text),
            Message::Press(control) => self.model.press(control),
            Message::PressIn(press) => self.model.press_in(press),
            Message::Letters(text) => self.model.letters(&text, self.now),
            Message::Delete => self.model.delete(),
            Message::Move { back } => self.model.move_focus(back),
            Message::Activate => self.model.activate(),
            Message::Choose(row) => self.model.choose(row),
            Message::Step(step) => self.model.step(step),
            Message::Back => self.model.back(),
            Message::CapsLock => self.caps_lock = caps_lock::is_on(Path::new(LIGHTS)),
            Message::Clicked => {
                return match self.model.field() {
                    Some(field) => operation::is_focused(field).map(Message::InField),
                    None => Task::done(Message::InField(false)),
                };
            }
            Message::InField(yes) => {
                // The field itself already knows.
                self.model.clicked(yes);
                return Task::none();
            }
        }
        let scroll = |list, y| operation::snap_to(list, RelativeOffset { x: 0.0, y });
        let scroll = match self.model.focus {
            Some(Control::Networks) if by_key => scroll(networks::LIST, self.model.wifi.position()),
            Some(Control::Sessions) if by_key => scroll(home::CONTENT, 0.0),
            Some(Control::Machines) if by_key => scroll(home::CONTENT, self.model.desk.position(self.model.machines())),
            _ => Task::none(),
        };
        let now = (self.model.focus, self.model.field());
        let keyboard = match now {
            _ if now == focus => Task::none(),
            (Some(Control::Field), Some(field)) => operation::focus(field),
            // Focusing what isn't a widget takes the keyboard away from the field.
            _ => operation::focus("nothing"),
        };
        Task::batch([scroll, keyboard])
    }

    fn view(&self) -> Element<'_, Message> {
        let battery = self.battery.as_ref().map(|(_, r)| *r);
        let panel = || panel::View {
            host: self.setup.server.host(),
            clock: &self.clock,
            clock_label: &self.clock_label,
            battery,
            model: &self.model,
        };
        match self.model.wifi.screen() {
            Some(Screen::List) => return networks::list(panel()),
            Some(Screen::Password(entry)) => return networks::password(panel(), entry, self.caps_lock),
            Some(Screen::Name { typed, problem }) => return networks::name(panel(), typed, problem.as_deref()),
            None => {}
        }
        match &self.model.phase {
            Phase::Starting => {
                let here = style::styled("Sunday", text_style::LABEL).into();
                column![topbar::view(here, &self.clock_label, battery, &self.model)].into()
            }
            Phase::Email { typed, problem } => panel::email(panel(), typed, problem.as_deref()),
            Phase::Key(key) => panel::key(panel(), key),
            Phase::Home { list } => home::view(home::View {
                clock: &self.clock,
                clock_label: &self.clock_label,
                battery,
                model: &self.model,
                list: list.as_ref(),
                now: self.now.calendar,
            }),
        }
    }

    /// The clock shows minutes; a one-second tick puts a new minute on screen
    /// within a second of it starting.
    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            time::every(Duration::from_secs(1)).map(|_| Message::Tick),
            Subscription::run_with(self.setup.clone(), worker::start).map(Message::Worker),
            Subscription::run(wifi::start).map(Message::Wifi),
            Subscription::run(sessions::start).map(Message::Sessions),
            event::listen_with(input),
        ])
    }
}

/// iced's buttons can't be reached with the keyboard, so moving between controls and
/// pressing them is the program's own work.
fn input(event: Event, status: event::Status, _: window::Id) -> Option<Message> {
    // Enter in a field has submitted it already. The button that has the focus after
    // that must not be pressed by the same key.
    let used = status == event::Status::Captured;
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(key), modifiers, repeat, .. }) => match key {
            Named::Tab => Some(Message::Move { back: modifiers.shift() }),
            Named::Enter | Named::Space if !repeat && !used => Some(Message::Activate),
            Named::ArrowUp => Some(Message::Step(Towards::Up)),
            Named::ArrowDown => Some(Message::Step(Towards::Down)),
            Named::ArrowLeft => Some(Message::Step(Towards::Left)),
            Named::ArrowRight => Some(Message::Step(Towards::Right)),
            Named::Home => Some(Message::Step(Towards::First)),
            Named::End => Some(Message::Step(Towards::Last)),
            Named::Delete if !repeat && !used => Some(Message::Delete),
            Named::Escape if !repeat => Some(Message::Back),
            Named::CapsLock => Some(Message::CapsLock),
            _ => None,
        },
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Character(_), text: Some(text), modifiers, .. })
            if !used && !modifiers.command() && !modifiers.alt() =>
        {
            Some(Message::Letters(text.to_string()))
        }
        Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(Message::Clicked),
        _ => None,
    }
}

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|e| panic!("{name} must be set: {e}"))
}

fn setup() -> worker::Setup {
    let server = Server::parse(&required(SERVER_VAR)).unwrap_or_else(|e| panic!("{SERVER_VAR}: {e}"));
    let state_directory: PathBuf = required(STATE_VAR).into();
    // Before there is a window, so that nothing is in the way of this exit status.
    if let Err(why) = Account::load(&state_directory, &server.origin()) {
        log::error!("{why}");
        std::process::exit(account::DAMAGED);
    }
    worker::Setup { server, state_directory }
}

fn scale() -> f32 {
    let raw = match std::env::var(SCALE_VAR) {
        Ok(v) => v,
        Err(e) => panic!("{SCALE_VAR} must be set (1.5 on the Framework 13): {e}"),
    };
    match raw.parse::<f32>() {
        Ok(s) if s.is_finite() && s > 0.0 => s,
        _ => panic!("{SCALE_VAR}={raw:?} is not a positive number"),
    }
}

fn main() -> iced::Result {
    env_logger::init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => home(),
        ["connect", slot] => {
            session::connect::run(slot, access);
            Ok(())
        }
        ["terminal"] => terminal::run(access()),
        _ => panic!("what to run is nothing, `connect <slot>` or `terminal`, not {arguments:?}"),
    }
}

fn access() -> Access {
    let worker::Setup { server, state_directory } = setup();
    Access { server, state_directory }
}

fn home() -> iced::Result {
    let scale = scale();
    log::info!("scale {scale}");
    iced::application(State::new, State::update, State::view)
        .title(|_: &State| String::from("Sunday"))
        .subscription(State::subscription)
        .theme(|_: &State| style::theme())
        .scale_factor(move |_| scale)
        .settings(style::settings())
        .window(style::window())
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_the_field_used_presses_nothing_else() {
        let key = |named| {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(named),
                modified_key: keyboard::Key::Named(named),
                physical_key: keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::default(),
                text: None,
                repeat: false,
            })
        };
        let press = |named, status| input(key(named), status, window::Id::unique());
        assert!(matches!(press(Named::Enter, event::Status::Ignored), Some(Message::Activate)));
        assert!(press(Named::Enter, event::Status::Captured).is_none());
        assert!(press(Named::Space, event::Status::Captured).is_none());
        // The field takes Esc for itself too, but it still means one screen back.
        assert!(matches!(press(Named::Escape, event::Status::Captured), Some(Message::Back)));
    }
}
