//! sunday-ui: Sunday's own screens, drawn full screen under the Cage compositor.
//!
//! Environment:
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

mod battery;
mod clock;
mod home;
mod icons;
mod style;

use std::time::Duration;

use iced::{Element, Subscription, time, window};
use jiff::Timestamp;

use battery::{Battery, Reading};
use clock::Clock;

const SCALE_VAR: &str = "SUNDAY_UI_SCALE";

#[derive(Debug, Clone, Copy)]
pub enum Message {
    Tick,
}

struct State {
    clock: Clock,
    clock_label: String,
    battery: Option<(Battery, Reading)>,
}

impl State {
    fn new() -> State {
        let clock = Clock::system();
        let clock_label = clock.label(Timestamp::now());
        let battery = Battery::find().map(|b| {
            let r = b.read();
            (b, r)
        });
        match &battery {
            Some((_, r)) => log::info!("battery: {}% {:?}", r.percent, r.charge),
            None => log::info!("no system battery; the top bar leaves the battery item out"),
        }
        State { clock, clock_label, battery }
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Tick => {
                self.clock_label = self.clock.label(Timestamp::now());
                if let Some((b, r)) = &mut self.battery {
                    *r = b.read();
                }
            }
        }
    }

    fn view(&self) -> Element<'_, Message> {
        home::view(home::View {
            clock: &self.clock_label,
            battery: self.battery.as_ref().map(|(_, r)| *r),
        })
    }

    /// The clock shows minutes; a one-second tick puts a new minute on screen
    /// within a second of it starting.
    fn subscription(&self) -> Subscription<Message> {
        time::every(Duration::from_secs(1)).map(|_| Message::Tick)
    }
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
