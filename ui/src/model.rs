//! What the screen shows, worked out from what the threads report and the person's
//! presses. Nothing here draws, waits or looks at the clock by itself. The Wi-Fi
//! screens, which can lie over any other, have their own part in join.rs.

use std::time::{Duration, Instant};

use jiff::Timestamp;

use crate::join::{Row, Screen, Step as RowStep, Wifi};
use crate::server::Machine;
use crate::signin::Step;
use crate::wifi;
use crate::worker::{Command, Event, Handle};

/// A server has to be silent for this long, or the network gone, before the screen says
/// so: a short blip isn't worth an alarm.
const OUTAGE_AFTER: Duration = Duration::from_secs(15);

/// The controls a person can move to and press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// The network, in the top bar.
    Network,
    /// The text field; no screen has two.
    Field,
    /// Shows or hides the password in the field.
    Show,
    /// The panel's main button. Enter in the field does the same.
    Continue,
    Cancel,
    ChangeEmail,
    Retry,
    ChooseNetwork,
    /// The list of networks is one control; the arrow keys move inside it.
    Networks,
    Close,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Phase {
    /// The worker hasn't said anything yet.
    Starting,
    Email { typed: String, problem: Option<String> },
    Key(KeyPhase),
    Home { list: Option<List> },
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct KeyPhase {
    pub email: String,
    /// How far sign-in is; `None` while waiting for the server.
    pub step: Option<Step>,
    /// The last key that was touched isn't registered.
    pub unknown_key: bool,
    /// Why sign-in stopped, if it did.
    pub stopped: Option<String>,
}

/// The machines, in the order to show them, and when the server last sent them.
#[derive(Debug, PartialEq, Eq)]
pub struct List {
    pub machines: Vec<Machine>,
    pub at: Timestamp,
}

/// A host that doesn't answer.
#[derive(Debug)]
pub struct Outage {
    pub host: String,
    pub reason: String,
    pub last_tried: Timestamp,
    since: Instant,
    /// It has lasted long enough to say so.
    shown: bool,
}

/// The same moment on the steady clock, for durations, and on the calendar, for showing.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub steady: Instant,
    pub calendar: Timestamp,
}

impl Now {
    pub fn read() -> Now {
        Now { steady: Instant::now(), calendar: Timestamp::now() }
    }
}

pub struct Model {
    pub phase: Phase,
    pub focus: Option<Control>,
    /// The controls there were when the focus was last settled.
    settled: Vec<Control>,
    pub wifi: Wifi,
    /// A request is on its way.
    pub trying: bool,
    /// The host that has just started answering again.
    pub recovered: Option<String>,
    outage: Option<Outage>,
    try_started: Option<Instant>,
    worker: Option<Handle>,
    /// Commands the worker hasn't heard yet. Until it has, what it reports is about
    /// something the person has already moved on from.
    unheard: usize,
}

impl Model {
    pub fn new() -> Model {
        Model {
            phase: Phase::Starting,
            focus: None,
            settled: Vec::new(),
            wifi: Wifi::default(),
            trying: false,
            recovered: None,
            outage: None,
            try_started: None,
            worker: None,
            unheard: 0,
        }
    }

    /// The outage to show, if there is one. Without a network nothing answers, and then
    /// the network is what to talk about.
    pub fn outage(&self) -> Option<&Outage> {
        self.outage.as_ref().filter(|o| o.shown && !self.wifi.no_network())
    }

    /// What can be pressed now, in Tab order.
    pub fn controls(&self) -> Vec<Control> {
        use Control::*;
        match self.wifi.screen() {
            Some(Screen::List) => {
                let close = self.wifi.can_close().then_some(Close);
                let networks = (!self.wifi.rows().is_empty()).then_some(Networks);
                return close.into_iter().chain(networks).collect();
            }
            Some(_) if self.wifi.joining() => return vec![Cancel],
            Some(Screen::Name { .. }) => return vec![Field, Cancel, Continue],
            Some(Screen::Password(_)) => return vec![Field, Show, Cancel, Continue],
            None => {}
        }
        let no_network = self.wifi.no_network();
        let of_phase: &[Control] = match &self.phase {
            Phase::Starting => &[],
            Phase::Email { .. } if no_network => &[ChooseNetwork, Field, Continue],
            Phase::Email { .. } => &[Field, Continue],
            Phase::Key(_) if no_network => &[ChooseNetwork, ChangeEmail],
            Phase::Key(key) if key.stopped.is_some() => &[ChangeEmail, Retry],
            Phase::Key(_) if self.outage().is_some() && !self.trying => &[ChangeEmail, Retry],
            Phase::Key(_) => &[ChangeEmail],
            Phase::Home { .. } if no_network => &[ChooseNetwork],
            Phase::Home { .. } if self.outage().is_some() => &[Retry],
            Phase::Home { .. } => &[],
        };
        // The top bar comes first.
        self.wifi.known().then_some(Network).into_iter().chain(of_phase.iter().copied()).collect()
    }

    /// Which text field is on the screen.
    pub fn field(&self) -> Option<&'static str> {
        match (self.wifi.screen(), &self.phase) {
            (Some(Screen::Password(_)), _) => Some("password"),
            (Some(Screen::Name { .. }), _) => Some("network-name"),
            (Some(Screen::List), _) => None,
            (None, Phase::Email { .. }) => Some("email"),
            (None, _) => None,
        }
    }

    /// When the controls change, puts the focus somewhere that exists. "Use a different email" never gets it
    /// unasked: a security key can also type characters and Enter when touched.
    fn settle_focus(&mut self) {
        let controls = self.controls();
        if controls == self.settled {
            return;
        }
        if !self.focus.is_some_and(|f| controls.contains(&f)) {
            use Control::*;
            self.focus = match self.phase {
                _ if self.wifi.screen().is_some() => [Field, Networks, Cancel].into_iter().find(|c| controls.contains(c)),
                Phase::Email { .. } => Some(Field),
                Phase::Key(_) => [ChooseNetwork, Retry].into_iter().find(|c| controls.contains(c)),
                _ => None,
            };
        }
        self.settled = controls;
    }

    pub fn tick(&mut self, now: Now) {
        if let Some(outage) = &mut self.outage {
            outage.shown = outage.shown || now.steady.duration_since(outage.since) >= OUTAGE_AFTER;
        }
        self.wifi.tick(now.steady, OUTAGE_AFTER, !matches!(self.phase, Phase::Home { .. }));
        self.settle_focus();
    }

    pub fn hear_wifi(&mut self, event: wifi::Event, now: Now) {
        let joining = self.wifi.joining();
        let back = self.wifi.hear(event, now.steady);
        // It didn't work, and the panel waits for something else to be typed.
        if joining && !self.wifi.joining() && self.wifi.screen().is_some() && self.field().is_some() {
            self.focus = Some(Control::Field);
        }
        self.network_changed(back, now);
    }

    /// Whether a network cable is connected.
    pub fn set_cable(&mut self, connected: bool, now: Now) {
        let back = self.wifi.set_cable(connected, now.steady);
        self.network_changed(back, now);
    }

    /// `back`: there is a network again, so what failed without one is worth trying.
    fn network_changed(&mut self, back: bool, now: Now) {
        if back && self.outage.is_some() {
            self.retry();
        }
        self.tick(now);
    }

    pub fn hear(&mut self, event: Event, now: Now) {
        match event {
            Event::Ready(handle) => self.worker = Some(handle),
            Event::Heard => self.unheard -= 1,
            event if self.unheard == 0 => self.apply(event, now),
            event => log::debug!("out of date: {event:?}"),
        }
        self.tick(now);
    }

    fn apply(&mut self, event: Event, now: Now) {
        match event {
            Event::Ready(_) | Event::Heard => unreachable!("handled by hear"),
            Event::AskEmail { current, problem } => {
                // Asked by the person: they may be typing already.
                if problem.is_some() {
                    self.answered();
                } else if matches!(self.phase, Phase::Email { .. }) {
                    return;
                }
                self.phase = Phase::Email { typed: current, problem };
            }
            Event::SigningIn { email } => match &self.phase {
                // The same wait for a key, with a fresh challenge.
                Phase::Key(key) if key.email == email && key.stopped.is_none() => {}
                _ => self.phase = Phase::Key(KeyPhase { email, ..KeyPhase::default() }),
            },
            Event::Step(step) => {
                self.answered();
                if let Phase::Key(key) = &mut self.phase {
                    key.step = Some(step);
                    if step == Step::Checking {
                        key.unknown_key = false;
                        self.recovered = None;
                    }
                }
            }
            Event::UnknownKey => {
                if let Phase::Key(key) = &mut self.phase {
                    key.unknown_key = true;
                    key.step = Some(Step::InsertKey);
                }
            }
            Event::Stopped(reason) => {
                self.answered();
                if let Phase::Key(key) = &mut self.phase {
                    key.stopped = Some(reason);
                }
            }
            Event::SignedIn => {
                if !matches!(self.phase, Phase::Home { .. }) {
                    self.phase = Phase::Home { list: None };
                }
            }
            Event::Machines(mut machines) => {
                self.answered();
                self.recovered = None;
                machines.sort_by_cached_key(|m| (!m.connected, m.name().to_lowercase()));
                self.phase = Phase::Home { list: Some(List { machines, at: now.calendar }) };
            }
            Event::Trying => {
                self.trying = true;
                self.try_started = Some(now.steady);
            }
            Event::Failed { host, reason } => {
                self.trying = false;
                self.recovered = None;
                if let Phase::Key(key) = &mut self.phase {
                    key.step = None;
                }
                let before = self.outage.take();
                self.outage = Some(Outage {
                    host,
                    reason,
                    last_tried: now.calendar,
                    since: before.as_ref().map(|o| o.since).or(self.try_started).unwrap_or(now.steady),
                    shown: before.is_some_and(|o| o.shown),
                });
            }
        }
    }

    /// Something answered, so an outage is over.
    fn answered(&mut self) {
        self.trying = false;
        if let Some(outage) = self.outage.take()
            && outage.shown
        {
            self.recovered = Some(outage.host);
        }
    }

    fn send(&mut self, command: Command) {
        let worker = self.worker.as_ref().expect("there is nothing to press before the worker is ready");
        worker.send(command);
        self.unheard += 1;
    }

    pub fn typed(&mut self, text: String) {
        if self.wifi.screen().is_some() {
            self.wifi.typed(text);
        } else if let Phase::Email { typed, problem } = &mut self.phase {
            *typed = text;
            *problem = None;
        }
        self.focus = Some(Control::Field);
    }

    fn retry(&mut self) {
        if let Phase::Key(key) = &mut self.phase {
            key.stopped = None;
            key.step = None;
        }
        self.trying = true;
        self.send(Command::Retry);
    }

    /// Enter on a row of the list of networks, or a click.
    pub fn choose(&mut self, row: Row) {
        self.wifi.choose(row);
        self.settle_focus();
    }

    /// The arrow keys, which only mean something in the list.
    pub fn step(&mut self, step: RowStep) {
        if self.focus == Some(Control::Networks) {
            self.wifi.step(step);
        }
    }

    /// Esc.
    pub fn back(&mut self) {
        self.wifi.back();
        self.settle_focus();
    }

    /// A press moves the screen on at once; the worker may take a while to hear of it.
    pub fn press(&mut self, control: Control) {
        if !self.controls().contains(&control) {
            return;
        }
        match control {
            Control::Field => self.focus = Some(Control::Field),
            Control::Network | Control::ChooseNetwork => self.wifi.open(),
            Control::Networks => {
                if let Some(row) = self.wifi.selected().cloned() {
                    self.wifi.choose(row);
                }
            }
            Control::Cancel | Control::Close => self.wifi.back(),
            Control::Show => {
                self.wifi.show_password();
                // After a click, back to typing.
                self.focus = self.focus.or(Some(Control::Field));
            }
            Control::Continue if self.wifi.screen().is_some() => {
                self.wifi.submit();
                if !self.wifi.joining() {
                    self.focus = Some(Control::Field);
                }
            }
            Control::Continue => {
                let Phase::Email { typed, problem } = &mut self.phase else { unreachable!("only offered with the field") };
                let email = typed.trim().to_owned();
                if email.is_empty() {
                    *problem = Some("Enter your email.".to_owned());
                    self.focus = Some(Control::Field);
                    return;
                }
                self.phase = Phase::Key(KeyPhase { email: email.clone(), ..KeyPhase::default() });
                self.send(Command::Email(email));
            }
            Control::ChangeEmail => {
                let Phase::Key(key) = &mut self.phase else { unreachable!("only offered while signing in") };
                self.phase = Phase::Email { typed: std::mem::take(&mut key.email), problem: None };
                self.send(Command::ChangeEmail);
            }
            Control::Retry => self.retry(),
        }
        self.settle_focus();
    }

    /// Tab, or Shift+Tab with `back`.
    pub fn move_focus(&mut self, back: bool) {
        let controls = self.controls();
        if controls.is_empty() {
            return;
        }
        let last = controls.len() - 1;
        let at = self.focus.and_then(|f| controls.iter().position(|c| *c == f));
        self.focus = Some(controls[match (at, back) {
            (None, false) => 0,
            (None, true) => last,
            (Some(i), false) => (i + 1) % controls.len(),
            (Some(0), true) => last,
            (Some(i), true) => i - 1,
        }]);
    }

    /// Enter or Space. The field handles its own keys.
    pub fn activate(&mut self) {
        if let Some(control) = self.focus.filter(|c| *c != Control::Field) {
            self.press(control);
        }
    }

    /// After a click: whether the field has the keyboard now. A click on anything else
    /// takes it away.
    pub fn clicked(&mut self, in_field: bool) {
        self.focus = in_field.then_some(Control::Field);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::test_handle;

    fn now() -> Now {
        Now { steady: Instant::now(), calendar: "2026-12-12T14:02:00Z".parse().unwrap() }
    }

    fn later(now: Now, seconds: u64) -> Now {
        Now { steady: now.steady + Duration::from_secs(seconds), ..now }
    }

    fn model() -> (Model, std::sync::mpsc::Receiver<Command>) {
        let (handle, commands) = test_handle();
        let mut m = Model::new();
        m.hear(Event::Ready(handle), now());
        (m, commands)
    }

    fn failed() -> Event {
        Event::Failed { host: "machines.example".into(), reason: "no answer".into() }
    }

    fn signing_in() -> Event {
        Event::SigningIn { email: "sam@example.com".into() }
    }

    fn key(m: &Model) -> &KeyPhase {
        match &m.phase {
            Phase::Key(key) => key,
            other => panic!("expected the key phase, found {other:?}"),
        }
    }

    #[test]
    fn asks_signs_in_and_lists() {
        let (mut m, commands) = model();
        let t = now();
        m.hear(Event::AskEmail { current: String::new(), problem: None }, t);
        assert_eq!(m.focus, Some(Control::Field));

        m.press(Control::Continue);
        assert!(matches!(&m.phase, Phase::Email { problem: Some(_), .. }), "an empty email stays");
        m.typed(" sam@example.com ".into());
        m.press(Control::Continue);
        assert!(matches!(commands.try_recv(), Ok(Command::Email(e)) if e == "sam@example.com"));
        assert_eq!(m.focus, None, "nothing a key could press by typing");

        for event in [Event::Heard, signing_in(), Event::Trying, Event::Step(Step::InsertKey), Event::Step(Step::TouchKey)] {
            m.hear(event, t);
        }
        assert_eq!(key(&m).step, Some(Step::TouchKey));

        // A fresh challenge doesn't disturb the screen.
        m.hear(signing_in(), t);
        m.hear(Event::Trying, t);
        assert_eq!(key(&m).step, Some(Step::TouchKey));

        m.hear(Event::Step(Step::Checking), t);
        m.hear(Event::SignedIn, t);
        assert_eq!(m.phase, Phase::Home { list: None });
    }

    #[test]
    fn machines_are_ordered() {
        let (mut m, _commands) = model();
        let machine = |name: &str, connected: bool| -> Machine {
            serde_json::from_value(serde_json::json!({"clientId": name, "connected": connected, "lastPong": 0})).unwrap()
        };
        let list = vec![machine("attic", false), machine("studio", true), machine("Den", true), machine("Annex", false)];
        m.hear(Event::Machines(list), now());
        let Phase::Home { list: Some(list) } = &m.phase else { panic!("{:?}", m.phase) };
        let names: Vec<&str> = list.machines.iter().map(Machine::name).collect();
        assert_eq!(names, ["Den", "studio", "Annex", "attic"]);
    }

    #[test]
    fn an_outage_shows_after_a_while_and_ends() {
        let (mut m, _commands) = model();
        let start = now();
        m.hear(signing_in(), start);
        m.hear(Event::Trying, start);
        m.hear(failed(), later(start, 1));
        m.tick(later(start, 14));
        assert!(m.outage().is_none());
        assert_eq!(m.controls(), [Control::ChangeEmail]);

        m.tick(later(start, 15));
        assert!(m.outage().is_some());
        assert_eq!(m.focus, Some(Control::Retry));

        // While it tries again there is nothing to retry.
        m.hear(Event::Trying, later(start, 16));
        assert_eq!(m.controls(), [Control::ChangeEmail]);
        assert_eq!(m.focus, None);
        m.hear(failed(), later(start, 17));
        assert!(m.outage().is_some(), "still the same outage");

        m.hear(Event::Step(Step::InsertKey), later(start, 20));
        assert!(m.outage().is_none());
        assert_eq!(m.recovered.as_deref(), Some("machines.example"));
    }

    /// What the worker says before it has heard about a press is about the past.
    #[test]
    fn late_events_are_ignored() {
        let (mut m, commands) = model();
        let t = now();
        m.hear(signing_in(), t);
        m.press(Control::ChangeEmail);
        assert!(matches!(commands.try_recv(), Ok(Command::ChangeEmail)));
        m.typed("alex@example.com".into());

        m.hear(signing_in(), t);
        m.hear(Event::Stopped("too late".into()), t);
        m.hear(Event::Heard, t);
        m.hear(Event::AskEmail { current: "sam@example.com".into(), problem: None }, t);
        assert_eq!(m.phase, Phase::Email { typed: "alex@example.com".into(), problem: None });
    }

    #[test]
    fn an_unknown_key_is_reported_until_another_answers() {
        let (mut m, _commands) = model();
        let t = now();
        m.hear(signing_in(), t);
        m.hear(Event::UnknownKey, t);
        m.hear(signing_in(), t);
        m.hear(Event::Step(Step::TouchKey), t);
        assert!(key(&m).unknown_key);
        m.hear(Event::Step(Step::Checking), t);
        assert!(!key(&m).unknown_key);
    }

    #[test]
    fn tab_goes_round() {
        let (mut m, _commands) = model();
        m.hear(Event::AskEmail { current: String::new(), problem: None }, now());
        for (back, expected) in [
            (false, Control::Continue),
            (false, Control::Field),
            (true, Control::Continue),
            (true, Control::Field),
        ] {
            m.move_focus(back);
            assert_eq!(m.focus, Some(expected));
        }
        // A click on nothing in particular takes the focus away for good, until Tab
        // starts again at the first control.
        m.clicked(false);
        m.tick(now());
        assert_eq!(m.focus, None);
        m.move_focus(false);
        assert_eq!(m.focus, Some(Control::Field));
    }

    fn wifi_state(m: &mut Model, networks: &[wifi::Network], now: Now) {
        m.hear_wifi(crate::join::tests::state(networks), now);
    }

    fn bramble(link: wifi::Link) -> wifi::Network {
        let network = crate::join::tests::network("Bramble", wifi::Security::Password);
        wifi::Network { link, known: link != wifi::Link::Offline, ..network }
    }

    fn with_wifi(m: &mut Model, now: Now) -> iced::futures::channel::mpsc::UnboundedReceiver<wifi::Command> {
        let (handle, commands) = wifi::test_handle();
        m.hear_wifi(wifi::Event::Ready(handle), now);
        commands
    }

    #[test]
    fn choosing_a_network_comes_before_signing_in() {
        let (mut m, commands) = model();
        let t = now();
        let _wifi = with_wifi(&mut m, t);
        m.hear(signing_in(), t);
        m.hear(Event::Trying, t);
        m.hear(failed(), t);
        wifi_state(&mut m, &[bramble(wifi::Link::Offline)], t);
        assert_eq!(m.wifi.screen(), Some(&Screen::List));
        assert_eq!((m.controls(), m.focus), (vec![Control::Networks], Some(Control::Networks)));

        m.activate();
        assert_eq!((m.field(), m.focus), (Some("password"), Some(Control::Field)));
        m.typed("correct horse".into());
        m.move_focus(false);
        m.activate();
        assert_eq!(m.focus, Some(Control::Show), "the keyboard stays on the button");
        m.press(Control::Continue);
        assert_eq!((m.controls(), m.focus), (vec![Control::Cancel], Some(Control::Cancel)));
        assert!(commands.try_recv().is_err(), "nothing to retry yet");

        // Sign-in goes on at once, without the wait it was in.
        m.hear_wifi(wifi::Event::Answer { number: 1, result: Ok(()) }, t);
        wifi_state(&mut m, &[bramble(wifi::Link::Online)], t);
        assert_eq!(m.wifi.screen(), None);
        assert!(matches!(commands.try_recv(), Ok(Command::Retry)));
        assert_eq!(m.controls(), [Control::Network, Control::ChangeEmail]);
        assert_eq!(m.focus, None, "nothing a key could press by typing");
    }

    #[test]
    fn a_refused_password_gives_the_field_back() {
        let (mut m, _commands) = model();
        let t = now();
        let _wifi = with_wifi(&mut m, t);
        wifi_state(&mut m, &[bramble(wifi::Link::Offline)], t);
        m.activate();
        m.typed("wrong horse".into());
        m.press(Control::Continue);
        m.hear_wifi(wifi::Event::Answer { number: 1, result: Err(wifi::JoinError::Failed) }, t);
        assert_eq!(m.focus, Some(Control::Field));
        m.back();
        assert_eq!(m.focus, Some(Control::Networks));
    }

    /// Without a network, that is what to say, and not that the server is silent.
    #[test]
    fn no_network_is_said_instead_of_an_outage() {
        let (mut m, _commands) = model();
        let t = now();
        let _wifi = with_wifi(&mut m, t);
        wifi_state(&mut m, &[bramble(wifi::Link::Online)], t);
        m.hear(signing_in(), t);
        m.hear(Event::Trying, t);
        m.hear(failed(), t);
        wifi_state(&mut m, &[bramble(wifi::Link::Offline)], t);
        m.tick(later(t, 15));
        assert!(m.wifi.no_network() && m.outage().is_none());
        assert_eq!(m.focus, Some(Control::ChooseNetwork));
        m.activate();
        assert_eq!(m.wifi.screen(), Some(&Screen::List));
        m.back();
        assert_eq!((m.wifi.screen(), m.focus), (None, Some(Control::ChooseNetwork)));
    }
}
