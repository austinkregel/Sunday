//! sunday-ui: Sunday's own screens, drawn full screen under the Cage compositor.
//!
//! Environment:
//!   SUNDAY_SERVER_URL
//!                    required; the compute-agent-server to sign in to, an https://
//!                    address with nothing after the host.
//!   STATE_DIRECTORY  required; where the email and the session are kept (systemd
//!                    sets it from StateDirectory=).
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
mod clock;
mod home;
mod icons;
mod key;
mod model;
mod panel;
mod server;
mod signin;
mod style;
#[cfg(test)]
mod testing;
mod topbar;
mod widgets;
mod worker;

use std::time::Duration;

use iced::keyboard::{self, key::Named};
use iced::widget::{column, operation};
use iced::{Element, Event, Subscription, Task, event, mouse, time, window};

use battery::{Battery, Reading};
use clock::Clock;
use model::{Control, Model, Now, Phase};
use server::Server;
use style::tokens::text_style;

const SCALE_VAR: &str = "SUNDAY_UI_SCALE";
const SERVER_VAR: &str = "SUNDAY_SERVER_URL";
const STATE_VAR: &str = "STATE_DIRECTORY";

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    Worker(worker::Event),
    /// The email field changed.
    Typed(String),
    Press(Control),
    /// Tab, or Shift+Tab.
    Move { back: bool },
    /// Enter or Space.
    Activate,
    Clicked,
    /// After a click, whether it was in the email field.
    InField(bool),
}

struct State {
    setup: worker::Setup,
    model: Model,
    now: Now,
    clock: Clock,
    clock_label: String,
    battery: Option<(Battery, Reading)>,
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
        State { setup, model: Model::new(), now, clock, clock_label, battery }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.now = Now::read();
        let focus = self.model.focus;
        match message {
            Message::Tick => {
                self.clock_label = self.clock.label(self.now.calendar);
                if let Some((b, r)) = &mut self.battery {
                    *r = b.read();
                }
                self.model.tick(self.now);
            }
            Message::Worker(event) => self.model.hear(event, self.now),
            Message::Typed(text) => self.model.typed(text),
            Message::Press(control) => self.model.press(control),
            Message::Move { back } => self.model.move_focus(back),
            Message::Activate => self.model.activate(),
            Message::Clicked => return operation::is_focused(panel::EMAIL_FIELD).map(Message::InField),
            Message::InField(yes) => {
                // The field itself already knows.
                self.model.clicked(yes);
                return Task::none();
            }
        }
        match self.model.focus {
            now if now == focus => Task::none(),
            Some(Control::EmailField) => operation::focus(panel::EMAIL_FIELD),
            // Focusing what isn't a widget takes the keyboard away from the field.
            _ => operation::focus("nothing"),
        }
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
        match &self.model.phase {
            Phase::Starting => {
                column![topbar::view(style::styled("Sunday", text_style::LABEL).into(), &self.clock_label, battery)].into()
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
            event::listen_with(input),
        ])
    }
}

/// iced's buttons can't be reached with the keyboard, so moving between controls and
/// pressing them is the program's own work.
fn input(event: Event, _: event::Status, _: window::Id) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(key), modifiers, repeat, .. }) => match key {
            Named::Tab => Some(Message::Move { back: modifiers.shift() }),
            Named::Enter | Named::Space if !repeat => Some(Message::Activate),
            _ => None,
        },
        Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(Message::Clicked),
        _ => None,
    }
}

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|e| panic!("{name} must be set: {e}"))
}

fn setup() -> worker::Setup {
    let server = Server::parse(&required(SERVER_VAR)).unwrap_or_else(|e| panic!("{SERVER_VAR}: {e}"));
    worker::Setup { server, state_directory: required(STATE_VAR).into() }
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
    let scale = scale();
    log::info!("scale {scale}");

    let mut app = iced::application(State::new, State::update, State::view)
        .title(|_: &State| String::from("Sunday"))
        .subscription(State::subscription)
        .theme(|_: &State| style::theme())
        .scale_factor(move |_| scale)
        .default_font(style::DEFAULT_FONT)
        .window(window::Settings {
            fullscreen: true,
            decorations: false,
            platform_specific: window::settings::PlatformSpecific {
                application_id: String::from("sunday-ui"),
                ..Default::default()
            },
            ..Default::default()
        });
    for (_, _, bytes) in style::FONTS {
        app = app.font(bytes);
    }
    app.run()
}
