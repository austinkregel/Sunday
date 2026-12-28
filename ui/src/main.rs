//! sunday-ui: Sunday's own screens, drawn full screen under the Cage compositor.
//!
//!   sunday-ui                 Home, and the screens before it.
//!   sunday-ui connect <slot>  a session, until there is something to show; then Cage takes
//!                             its place, with the next one inside (session/connect.rs).
//!   sunday-ui terminal        a session's window (terminal.rs).
//!   sunday-ui screen <file>   before Cage: writes how large things are drawn (screen.rs).
//!
//! The two parts of a session are started by systemd and by each other, not by hand.
//!
//! Environment:
//!   SUNDAY_SERVER_URL
//!                    the compute-agent-server to sign in to, an https:// address with
//!                    nothing after the host. Without it, Home asks for one the first
//!                    time and keeps it in the state directory (kit/src/environment.rs).
//!   STATE_DIRECTORY  required; where the email and the session are kept (systemd
//!                    sets it from StateDirectory=).
//!   SUNDAY_RUN       required; the directory with the sessions' sockets (/run).
//!   SUNDAY_UI_SCALE  required; logical-to-physical scale, from `sunday-ui screen` (1.5 on the
//!                    Framework 13's 2256x1504 panel: the design's 1504x1003 artboards).
//!   RUST_LOG         log filter for env_logger (for example `info`).
//!
//! Exactly one renderer is built in: `gpu` (wgpu; the device) or `software`
//! (tiny-skia; a development display without a usable GPU).

#[cfg(not(any(feature = "gpu", feature = "software")))]
compile_error!("build with exactly one renderer: --features gpu or --features software");
#[cfg(all(feature = "gpu", feature = "software"))]
compile_error!("build with exactly one renderer, not both: gpu and software are exclusive");

mod bluetooth;
mod caps_lock;
mod clock;
mod cues;
mod desk;
#[cfg(test)]
mod fake_bluez;
#[cfg(test)]
mod fake_iwd;
#[cfg(test)]
mod fake_updater;
mod games;
mod guard;
mod home;
mod install;
mod join;
mod key;
mod known;
mod lock;
mod model;
mod moonlight;
mod networks;
mod pads;
mod panel;
mod power;
mod report;
mod reporting;
mod screen;
mod session;
mod sessions;
mod settings;
mod settings_page;
mod signin;
mod sound;
mod terminal;
mod timezone;
#[cfg(test)]
mod testing;
mod topbar;
mod updates;
mod wifi;
mod worker;
mod volume;
mod zones;

use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::keyboard::{self, key::Named};
use iced::widget::operation::{self, RelativeOffset};
use iced::widget::stack;
use iced::{Element, Event, Subscription, Task, event, mouse, time, window};

use sunday_kit::environment::{self, access, required, scale};
use sunday_kit::{account, battery, icons, server, style, threads, widgets};

use account::Access;
use battery::{News, Notice};
use clock::Clock;
use cues::Family;
use desk::Towards;
use join::{Row, Screen};
use model::{Control, Model, Now, Phase, Press};
use server::Server;
use settings::{About, Appearance, Families, Item};
use sound::Sound;
use style::tokens::size;
use volume::Volume;
use zones::Zones;

const NETWORK_INTERFACES: &str = "/sys/class/net";
const LIGHTS: &str = "/sys/class/leds";
/// Where Home runs (package/sunday-ui/sunday-ui.service).
const HOME_CONSOLE: &str = "tty1";

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    /// What came of checking the server that was typed.
    ServerChecked(Server, Result<(), String>),
    Worker(worker::Event),
    Wifi(wifi::Event),
    Bluetooth(bluetooth::Event),
    Reporting(reporting::Event),
    /// How things stand with updates, or why that can't be known.
    Updates(Result<updates::State, String>),
    Sessions(sessions::Event),
    Games(games::Event),
    Guard(guard::Event),
    Battery(News),
    /// The screen is about to be drawn.
    Frame,
    /// The text field changed.
    Typed(String),
    Press(Control),
    /// The same, in one of Home's lists.
    PressIn(Press),
    /// A row in the list of networks was clicked.
    Choose(Row),
    /// A time zone was clicked.
    Zone(String),
    /// A row of settings was clicked.
    Row(Item),
    /// One of what a machine offers to stream was clicked.
    App(usize),
    /// A Play button for a family of sounds.
    Sample(Family),
    /// A paired gamepad's Forget button.
    ForgetPad(usize),
    SendReport,
    /// The volume slider, with the mouse.
    Slide(u8),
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
    state_directory: PathBuf,
    /// Until the person has said which server, when the image names none.
    setup: Option<Access>,
    model: Model,
    now: Now,
    clock: Clock,
    clock_label: String,
    battery: News,
    caps_lock: bool,
    sound: Sound,
    about: About,
}

impl State {
    fn new() -> State {
        let state_directory = environment::state_directory();
        let now = Now::read();
        let appearance = Appearance::remembered(&state_directory);
        let mut clock = match zones::remembered(&state_directory).map(|zone| Clock::of(&zone)) {
            Some(Ok(clock)) => clock,
            // The clock names the zone then, and another one can be chosen.
            Some(Err(why)) => {
                log::error!("the time zone that was chosen can't be used: {why}");
                Clock::system()
            }
            None => Clock::system(),
        };
        clock.set_look(appearance);
        let clock_label = clock.label(now.calendar);
        let caps_lock = caps_lock::is_on(Path::new(LIGHTS));
        let volume = Volume::remembered(&state_directory);
        let mut model = Model::new(Zones::new(zones::load()), volume, appearance, Families::remembered(&state_directory));
        model.install.target = install::target();
        model.pads = pads::Pads::new(settings::bluetooth_remembered(&state_directory));
        model.reporting = reporting::Reporting::new(settings::reporting_remembered(&state_directory));
        let setup = match environment::server(&state_directory) {
            Ok(Some((server, source))) => {
                log::info!("server {} ({source:?})", server.origin());
                model.server = Some((server.clone(), source));
                Some(environment::checked(server, state_directory.clone()))
            }
            Ok(None) => {
                model.ask_server(None);
                None
            }
            Err(why) => {
                log::error!("{why}");
                model.ask_server(Some("The address that was kept here can't be used. Enter it again.".to_owned()));
                None
            }
        };
        model.set_cable(wifi::cable_connected(Path::new(NETWORK_INTERFACES)), now);
        State { state_directory, setup, model, now, clock, clock_label, battery: News::default(), caps_lock, sound: Sound::start(volume), about: About::read() }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.now = Now::read();
        let focus = (self.model.focus, self.model.field());
        let volume = self.model.volume;
        let (appearance, families, bluetooth) = (self.model.appearance, self.model.families, self.model.pads.on);
        let reports = self.model.reporting.on;
        // The keys that can move to a row out of view. A click is on one in view.
        // Laying a question over Settings loses where the page was scrolled to.
        let asked = self.model.shown_settings().is_some_and(|open| open.asking.is_some());
        let by_key = matches!(message, Message::Step(_) | Message::Back | Message::Activate | Message::Letters(_) | Message::Move { .. });
        match message {
            Message::Tick => {
                self.clock_label = self.clock.label(self.now.calendar);
                self.caps_lock = caps_lock::is_on(Path::new(LIGHTS));
                self.model.set_cable(wifi::cable_connected(Path::new(NETWORK_INTERFACES)), self.now);
            }
            Message::ServerChecked(server, result) => {
                let result = result.and_then(|()| {
                    environment::remember_server(&self.state_directory, &server).map_err(|e| format!("Sunday can't keep the address: {e}."))
                });
                if result.is_ok() {
                    log::info!("server {} (Device)", server.origin());
                    self.model.server = Some((server.clone(), environment::Source::Device));
                    self.setup = Some(environment::checked(server, self.state_directory.clone()));
                }
                self.model.server_checked(result);
            }
            Message::Worker(event) => self.model.hear(event, self.now),
            Message::Wifi(event) => self.model.hear_wifi(event, self.now),
            Message::Bluetooth(event) => self.model.hear_bluetooth(event, self.now),
            Message::Reporting(event) => self.model.reporting.hear(event),
            Message::Updates(state) => self.model.updates.hear(state),
            Message::Sessions(event) => self.model.hear_sessions(event, self.now),
            Message::Games(event) => self.model.hear_games(event, self.now),
            Message::Guard(event) => self.model.hear_guard(event, self.now),
            Message::Battery(news) => {
                self.battery = news;
                self.model.hear_battery(news);
            }
            Message::Frame => self.model.lock.frame(),
            Message::Typed(text) => self.model.typed(text),
            Message::Press(control) => self.model.press(control),
            Message::PressIn(press) => self.model.press_in(press),
            Message::Letters(text) => self.model.letters(&text, self.now),
            Message::Delete => self.model.delete(),
            Message::Move { back } => self.model.move_focus(back),
            Message::Activate => self.model.activate(),
            Message::Zone(name) => self.model.zones.choose(name),
            Message::Row(item) => self.model.press_row(item),
            Message::App(index) => self.model.press_app(index),
            Message::Sample(family) => self.model.play(family),
            Message::ForgetPad(at) => self.model.forget_pad(at),
            Message::SendReport => self.model.send_report(),
            Message::Slide(percent) => self.model.slide(percent),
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
        if std::mem::take(&mut self.model.leave_server) {
            // Its worker has ended. The address stays kept until another one answers.
            self.setup = None;
        }
        let check = self.model.check.take().map(|server| Task::perform(check(server.clone()), move |result| Message::ServerChecked(server.clone(), result)));
        if let Some(zone) = self.model.zones.take_chosen() {
            self.set_zone(&zone);
        }
        if self.model.volume != volume {
            self.sound.set(self.model.volume);
            if let Err(e) = self.model.volume.remember(&self.state_directory) {
                log::error!("the volume can't be saved: {e}");
            }
        }
        if self.model.appearance != appearance {
            self.clock.set_look(self.model.appearance);
            self.clock_label = self.clock.label(self.now.calendar);
            if let Err(e) = self.model.appearance.remember(&self.state_directory) {
                log::error!("how the clock looks can't be saved: {e}");
            }
        }
        if self.model.families != families
            && let Err(e) = self.model.families.remember(&self.state_directory)
        {
            log::error!("which sounds play can't be saved: {e}");
        }
        if self.model.pads.on != bluetooth
            && let Err(e) = settings::remember_bluetooth(&self.state_directory, self.model.pads.on)
        {
            log::error!("whether Bluetooth is on can't be saved: {e}");
        }
        if self.model.reporting.on != reports
            && let Err(e) = settings::remember_reporting(&self.state_directory, self.model.reporting.on)
        {
            log::error!("whether the device reports can't be saved: {e}");
        }
        self.play();
        let scroll = |list, y| operation::snap_to(list, RelativeOffset { x: 0.0, y });
        let scroll = match self.model.focus {
            Some(Control::Networks) if by_key => scroll(networks::LIST, self.model.wifi.position()),
            Some(Control::Sessions) if by_key => scroll(home::CONTENT, 0.0),
            Some(Control::Machines) if by_key => scroll(home::CONTENT, self.model.desk.position(self.model.machines())),
            Some(Control::Rows(_) | Control::Close) if (by_key || asked) && self.model.shown_settings().is_some() => {
                scroll(settings_page::CONTENT, self.model.settings_position())
            }
            _ => Task::none(),
        };
        let now = (self.model.focus, self.model.field());
        let keyboard = match now {
            _ if now == focus => Task::none(),
            (Some(Control::Field), Some(field)) => operation::focus(field),
            // Focusing what isn't a widget takes the keyboard away from the field.
            _ => operation::focus("nothing"),
        };
        Task::batch([scroll, keyboard].into_iter().chain(check))
    }

    /// Plays what there is to hear now, of the families that are on. What belongs to Home's
    /// screens isn't heard over a session. Play buttons are on Home, and play any family.
    fn play(&mut self) {
        for sample in std::mem::take(&mut self.model.samples) {
            self.sound.play(sample);
        }
        let families = self.model.families;
        let cues: Vec<_> = std::mem::take(&mut self.model.cues).into_iter().filter(|cue| families.plays(cue.family())).collect();
        if cues.is_empty() {
            return;
        }
        let on_home = sunday_guard::shown_console().map(|console| console == HOME_CONSOLE).unwrap_or_else(|e| {
            log::error!("which console is on the screen: {e}");
            false
        });
        for cue in cues.into_iter().filter(|cue| on_home || !cue.only_on_home()) {
            self.sound.play(cue);
        }
    }

    fn set_zone(&mut self, zone: &str) {
        match Clock::of(zone).and_then(|clock| zones::remember(&self.state_directory, zone).map(|()| clock)) {
            Ok(clock) => {
                self.clock_label = clock.label(self.now.calendar);
                self.clock = clock;
                self.model.back();
            }
            Err(why) => self.model.zones.failed(why),
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let battery = self.battery;
        // Home itself has a banner for it.
        let mut notice = matches!(battery.notice, Some(Notice::Ending(..) | Notice::Cancelled(_)));
        let panel = || panel::View {
            host: self.setup.as_ref().map(|setup| setup.server.host()),
            clock: &self.clock,
            clock_label: &self.clock_label,
            battery,
            model: &self.model,
        };
        let screen = match (self.model.wifi.screen(), &self.model.phase) {
            _ if !self.model.lock.is_known() => panel::starting(panel()),
            (Some(Screen::List), _) => networks::list(panel()),
            (Some(Screen::Password(entry)), _) => networks::password(panel(), entry, self.caps_lock),
            (Some(Screen::Name { typed, problem }), _) => networks::name(panel(), typed, problem.as_deref()),
            (None, _) if let Some(ask) = &self.model.zones.ask => timezone::view(panel(), ask, self.now.calendar),
            (None, Phase::Server { typed, problem, checking }) => panel::server(panel(), typed, problem.as_deref(), *checking),
            (None, Phase::Starting) => panel::starting(panel()),
            (None, Phase::Email { typed, problem }) => panel::email(panel(), typed, problem.as_deref()),
            (None, Phase::Key(key)) => panel::key(panel(), key),
            (None, Phase::Home { .. }) if self.model.locked_screen() => panel::locked(panel()),
            (None, Phase::Home { .. }) if let Some(open) = self.model.shown_settings() => settings_page::view(settings_page::View {
                clock: &self.clock,
                clock_label: &self.clock_label,
                battery,
                model: &self.model,
                open,
                about: &self.about,
            }),
            (None, Phase::Home { list }) => {
                notice &= matches!(battery.notice, Some(Notice::Cancelled(_)));
                home::view(home::View {
                    clock: &self.clock,
                    clock_label: &self.clock_label,
                    battery,
                    model: &self.model,
                    list: list.as_ref(),
                    now: self.now.calendar,
                })
            }
        };
        // Signed in, the image's version is in the corner (Home and Settings).
        let screen = match &self.model.phase {
            Phase::Home { .. } if self.model.wifi.screen().is_none() && !self.model.locked_screen() => version(screen, &self.about.version),
            _ => screen,
        };
        let screen = match &self.model.lock.menu {
            Some(menu) => power::over(screen, menu, &self.model),
            None => screen,
        };
        let battery = battery.notice.filter(|_| notice).map(|notice| battery::view(notice, None));
        let volume = self.model.volume_changed().then(|| volume::notice(self.model.volume, self.sound.problem()));
        let notices: Vec<_> = battery.into_iter().chain(volume).collect();
        let notices = (!notices.is_empty()).then(|| widgets::notices(size::TOPBAR_HEIGHT, notices));
        stack![screen].extend(notices).into()
    }

    /// The clock shows minutes; a one-second tick puts a new minute on screen
    /// within a second of it starting.
    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            time::every(Duration::from_secs(1)).map(|_| Message::Tick),
            match &self.setup {
                Some(setup) => Subscription::run_with(setup.clone(), worker::start).map(Message::Worker),
                None => Subscription::none(),
            },
            match &self.setup {
                Some(setup) => Subscription::run_with(setup.clone(), reporting::start).map(Message::Reporting),
                None => Subscription::none(),
            },
            Subscription::run(wifi::start).map(Message::Wifi),
            Subscription::run(bluetooth::start).map(Message::Bluetooth),
            Subscription::run(updates::start).map(Message::Updates),
            Subscription::run(sessions::start).map(Message::Sessions),
            Subscription::run(games::start).map(Message::Games),
            Subscription::run(guard::start).map(Message::Guard),
            Subscription::run(battery::start).map(Message::Battery),
            if self.model.lock.is_uncovered() { window::frames().map(|_| Message::Frame) } else { Subscription::none() },
            event::listen_with(input),
        ])
    }
}

/// Whether Sunday can sign in to a server, on a thread of its own: it waits for the network.
async fn check(server: Server) -> Result<(), String> {
    let (answer, answered) = iced::futures::channel::oneshot::channel();
    std::thread::Builder::new().name("check-server".into()).spawn(move || {
        let result = signin::check(&server).map_err(|e| match e {
            signin::SignInError::Unexpected(why) => format!("{} doesn't look like a Sunday server: {why}.", server.host()),
            other => other.to_string(),
        });
        let _ = answer.send(result);
    }).expect("cannot start a thread to check the server");
    answered.await.expect("the check ends with an answer")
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
            if !used && !modifiers.command() && !modifiers.alt() && !modifiers.logo() =>
        {
            Some(Message::Letters(text.to_string()))
        }
        Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(Message::Clicked),
        _ => None,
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
        ["screen", file] => {
            screen::run(Path::new(file));
            Ok(())
        }
        _ => panic!("what to run is nothing, `connect <slot>`, `terminal` or `screen <file>`, not {arguments:?}"),
    }
}

/// The image's version, small and muted in the bottom-left corner of a screen.
fn version<'a>(screen: Element<'a, Message>, version: &'a str) -> Element<'a, Message> {
    use iced::widget::container;
    use style::tokens::{space as sp, text_style as ts};
    let words = style::styled(version, ts::CAPTION).color(style::PALETTE.ink_muted);
    let corner = container(words).padding(sp::S4).align_left(iced::Length::Fill).align_bottom(iced::Length::Fill);
    stack![screen, corner].into()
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
        .window(style::window("sunday-ui"))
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
