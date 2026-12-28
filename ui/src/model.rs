//! What the screen shows, worked out from what the threads report and the person's
//! presses. Nothing here draws, waits or looks at the clock by itself. The Wi-Fi
//! screens, which can lie over any other, have their own part in join.rs, and sessions have
//! theirs in desk.rs.

use std::time::{Duration, Instant};

use jiff::Timestamp;

use crate::cues::{self, Cue, Family};
use crate::desk::{self, Desk, Game, OnMachine, RowButton, Sheet, Stop, Towards};
use crate::bluetooth::{self, Act};
use crate::games;
use crate::moonlight;
use crate::guard;
use crate::install::{self, Install, Installing};
use crate::join::{Row, Screen, Step as RowStep, Wifi};
use crate::lock::{Lock, Menu, Way};
use crate::pads::Pads;
use crate::reporting::Reporting;
use crate::server::{Machine, Server};
use crate::sessions;
use crate::signin::Step;
use crate::updates::{self, Updates};
use crate::session::{Kind, State, Stream};
use crate::settings::{self, Appearance, Families, Group, Item, Open, Page, Question, Report, There};
use sunday_kit::environment::Source;
use crate::wifi::{self, JoinError};
use crate::worker::{Command, Event, Handle};
use crate::volume::Volume;
use crate::zones::Zones;
use sunday_guard::{Ask, Say};

/// A server has to be silent for this long, or the network gone, before the screen says
/// so: a short blip isn't worth an alarm.
const OUTAGE_AFTER: Duration = Duration::from_secs(15);
/// How long the volume is shown after it was changed.
const VOLUME_FOR: Duration = Duration::from_secs(2);

/// The controls a person can move to and press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// The network, in the top bar.
    Network,
    /// The clock there, which asks for the time zone.
    Clock,
    /// Opens Settings, from the top bar.
    Settings,
    /// A group of rows on a settings page; the arrow keys move inside it.
    Rows(Group),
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
    /// So are the strip of sessions and the list of machines.
    Sessions,
    Machines,
    /// A session type in the picker.
    Choice(Kind),
    /// What a machine offers to stream; the arrow keys move inside it.
    Apps,
    /// Pairs with Sunshine again.
    PairAgain,
    /// The picker's main button.
    Open,
    EndSession,
    /// The other way out of the question before that: to what would be lost.
    ShowSession,
    /// Opens the power menu, from the top bar.
    Power,
    /// What is in it.
    LockNow,
    Sleep,
    Restart,
    PowerOff,
    /// Restart or switch off, although something would be lost.
    Anyway,
    /// The main button of a question in Settings.
    Confirm,
    /// Unlock with a key that is new here, by signing in.
    Anew,
    /// Back from there to a key that is known.
    Known,
}

/// A press on something inside one of Home's two lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    Stop(Stop),
    Row(String),
    /// A button in a machine's row.
    Button(String, RowButton),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Phase {
    /// Which server to sign in to, the first time, when the image names none.
    Server { typed: String, problem: Option<String>, checking: bool },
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
    pub desk: Desk,
    pub lock: Lock,
    pub zones: Zones,
    /// What had the keyboard before something opened over Home.
    beneath: Option<Control>,
    /// A request is on its way.
    pub trying: bool,
    /// The host that has just started answering again.
    pub recovered: Option<String>,
    outage: Option<Outage>,
    try_started: Option<Instant>,
    worker: Option<Handle>,
    games: Option<games::Handle>,
    /// The number of the last piece of work given to the games thread.
    jobs: u64,
    /// The work that the picker waited for last. It is cancelled once the picker doesn't.
    waiting: Option<u64>,
    /// The guard has heard that something is being paired, and keeps the device open.
    pairing: bool,
    /// Commands the worker hasn't heard yet. Until it has, what it reports is about
    /// something the person has already moved on from.
    unheard: usize,
    pub volume: Volume,
    volume_until: Option<Instant>,
    /// What there is to hear, until it is taken from here.
    pub cues: Vec<Cue>,
    /// A server to check before it is kept, until it is taken from here.
    pub check: Option<Server>,
    pub settings: Option<Open>,
    /// Who is signed in, once the worker has said.
    pub email: Option<String>,
    /// The server, and whether the image named it or the device asked for it.
    pub server: Option<(Server, Source)>,
    /// The person has chosen to change the server. The worker has ended; until it is taken
    /// from here, the old server is still set.
    pub leave_server: bool,
    pub appearance: Appearance,
    pub families: Families,
    pub pads: Pads,
    pub report: Report,
    /// Installing Sunday onto the internal disk.
    pub install: Install,
    pub updates: Updates,
    pub reporting: Reporting,
    /// What Play buttons asked to hear, whichever families are on, until it is taken from here.
    pub samples: Vec<Cue>,
    battery: cues::Battery,
    sounded: Sounded,
}

/// The kinds of session a machine offers, in the picker's order.
pub fn kinds(machine: &Machine) -> Vec<Kind> {
    let terminal = machine.terminal().is_ok().then_some(Kind::Terminal);
    let game = machine.sunshine().is_some_and(|sunshine| sunshine.is_ok()).then_some(Kind::Game);
    terminal.into_iter().chain(game).collect()
}

/// What was heard last, for what has an end that can be heard too.
#[derive(Default)]
struct Sounded {
    no_network: bool,
    /// Somebody joined a network, and the next thing is that it is there.
    joined: bool,
    no_server: bool,
}

impl Model {
    pub fn new(zones: Zones, volume: Volume, appearance: Appearance, families: Families) -> Model {
        Model {
            phase: Phase::Starting,
            focus: None,
            settled: Vec::new(),
            wifi: Wifi::default(),
            desk: Desk::default(),
            lock: Lock::default(),
            zones,
            beneath: None,
            trying: false,
            recovered: None,
            outage: None,
            try_started: None,
            worker: None,
            games: None,
            jobs: 0,
            waiting: None,
            pairing: false,
            unheard: 0,
            volume,
            volume_until: None,
            cues: Vec::new(),
            check: None,
            settings: None,
            email: None,
            server: None,
            leave_server: false,
            appearance,
            families,
            pads: Pads::default(),
            report: Report::None,
            install: Install::default(),
            updates: Updates::default(),
            reporting: Reporting::new(true),
            samples: Vec::new(),
            battery: cues::Battery::default(),
            sounded: Sounded::default(),
        }
    }

    /// Asks which server to sign in to. `problem`: what was wrong with the one that was kept.
    pub fn ask_server(&mut self, problem: Option<String>) {
        self.phase = Phase::Server { typed: String::new(), problem, checking: false };
        self.settle();
    }

    /// The server that was checked, or why it can't be used. Kept, it is the one from now on.
    pub fn server_checked(&mut self, result: Result<(), String>) {
        let Phase::Server { problem, checking, .. } = &mut self.phase else { unreachable!("a server is checked only while Home asks for one") };
        match result {
            Ok(()) => self.phase = Phase::Starting,
            Err(why) => (*problem, *checking) = (Some(why), false),
        }
        self.settle();
    }

    /// The outage to show, if there is one. Without a network nothing answers, and then
    /// the network is what to talk about.
    pub fn outage(&self) -> Option<&Outage> {
        self.outage.as_ref().filter(|o| o.shown && !self.wifi.no_network())
    }

    /// What can be pressed now, in Tab order.
    pub fn controls(&self) -> Vec<Control> {
        use Control::*;
        match &self.lock.menu {
            Some(Menu::Choose { .. }) => return self.lock.can_lock().then_some(LockNow).into_iter().chain([Sleep, Restart, PowerOff]).collect(),
            // What isn't saved can only be seen while the device is open.
            Some(Menu::Sure(_)) if self.lock.is_open() => return vec![Cancel, Anyway, ShowSession],
            Some(Menu::Sure(_)) => return vec![Cancel, Anyway],
            None => {}
        }
        if !self.lock.is_known() {
            return Vec::new();
        }
        match self.wifi.screen() {
            Some(Screen::List) => {
                let close = self.wifi.can_close().then_some(Close);
                let networks = (!self.wifi.rows().is_empty()).then_some(Networks);
                return [Power].into_iter().chain(close).chain(networks).collect();
            }
            Some(_) if self.wifi.joining() => return vec![Power, Cancel],
            Some(Screen::Name { .. }) => return vec![Power, Field, Cancel, Continue],
            Some(Screen::Password(_)) => return vec![Power, Field, Show, Cancel, Continue],
            None => {}
        }
        let top = self.wifi.known().then_some(Network).into_iter();
        if self.zones.ask.is_some() {
            return top.chain([Power, Close, Field]).collect();
        }
        // The clock on a locked device is its owner's, and so are the settings.
        let settings = (self.signed_in() && self.settings.is_none()).then_some(Settings);
        let top = top.chain(self.lock.is_open().then_some(Clock)).chain(settings).chain([Power]);
        if self.locked_screen() {
            return top.chain([Anew]).chain(self.lock.key.stopped.is_some().then_some(Retry)).collect();
        }
        if let Some(sheet) = self.sheet() {
            return match sheet {
                Sheet::End(slot) if self.desk.tile(*slot).is_some_and(|tile| !tile.unsaved.is_empty()) => vec![Cancel, EndSession, ShowSession],
                Sheet::End(_) => vec![Cancel, EndSession],
                Sheet::Open { machine, kind, game, .. } => {
                    // With a reason not to, a kind is only there to choose another.
                    let kinds = self.picked().map(kinds).unwrap_or_default();
                    let shown = kinds.len() > 1 || self.refusal().is_none();
                    let choices = kinds.into_iter().filter(|_| shown).map(Choice);
                    let rest: Vec<Control> = match (kind, game) {
                        // It is there already, so there is nothing to choose.
                        _ if matches!(self.desk.on(machine, *kind), OnMachine::Running(_)) => vec![Open],
                        _ if self.refusal().is_some() => vec![Cancel],
                        (Kind::Terminal, _) => vec![Field, Open],
                        (Kind::Game, Game::None) => vec![],
                        (Kind::Game, Game::Looking { .. } | Game::Pairing { .. }) => vec![Cancel],
                        (Kind::Game, Game::Apps { apps, .. }) if apps.is_empty() => vec![Retry],
                        (Kind::Game, Game::Apps { .. }) => vec![Apps, Open],
                        (Kind::Game, Game::Failed { was_paired: true, .. }) => vec![PairAgain, Retry],
                        (Kind::Game, Game::Failed { .. }) => vec![Retry],
                    };
                    choices.chain(rest).collect()
                }
            };
        }
        if let Some(open) = self.shown_settings() {
            match open.asking {
                Some(Question::Install) => return vec![Field, Cancel, Confirm],
                Some(_) => return vec![Cancel, Confirm],
                None => {}
            }
            return top.chain([Close]).chain(open.page.groups(self.there()).into_iter().map(Rows)).collect();
        }
        let no_network = self.wifi.no_network();
        let of_phase: &[Control] = match &self.phase {
            Phase::Starting | Phase::Server { checking: true, .. } => &[],
            Phase::Server { .. } if no_network => &[ChooseNetwork, Field, Continue],
            Phase::Server { .. } => &[Field, Continue],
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
        let lists: &[Control] = match &self.phase {
            Phase::Home { .. } if self.machines().is_empty() => &[Sessions],
            Phase::Home { .. } => &[Sessions, Machines],
            _ => &[],
        };
        let allowed = |control: &Control| *control != ChangeEmail || self.can_change_email();
        let of_phase = of_phase.iter().copied().filter(allowed);
        let known = (matches!(self.phase, Phase::Key(_)) && self.lock.can_go_back()).then_some(Known);
        // The top bar comes first.
        top.chain(known).chain(of_phase).chain(lists.iter().copied()).collect()
    }

    /// Home is open to someone who has signed in.
    pub fn signed_in(&self) -> bool {
        self.lock.is_open() && matches!(self.phase, Phase::Home { .. })
    }

    /// What the settings pages have to show now.
    pub fn there(&self) -> There {
        There {
            wifi: self.wifi.known(),
            bluetooth: self.pads.adapter().is_ok(),
            bluetooth_on: self.pads.is_on(),
            paired: self.pads.paired().len(),
            found: self.pads.found().len(),
        }
    }

    /// Settings, unless something lies over them.
    pub fn shown_settings(&self) -> Option<&Open> {
        self.settings.as_ref().filter(|_| self.signed_in() && self.wifi.screen().is_none() && self.zones.ask.is_none())
    }

    /// The device is locked, and a key that is known here opens it.
    pub fn locked_screen(&self) -> bool {
        self.lock.is_locked() && matches!(self.phase, Phase::Home { .. })
    }

    /// Somebody else who signs in must not find what the person before them has open.
    pub fn can_change_email(&self) -> bool {
        !self.lock.is_locked() || self.desk.running() == 0
    }

    pub fn machines(&self) -> &[Machine] {
        match &self.phase {
            Phase::Home { list: Some(list) } => &list.machines,
            _ => &[],
        }
    }

    fn machine(&self, id: &str) -> Option<&Machine> {
        self.machines().iter().find(|machine| machine.id() == id)
    }

    /// What lies over Home, unless the Wi-Fi screens lie over both.
    pub fn sheet(&self) -> Option<&Sheet> {
        self.desk.sheet.as_ref().filter(|_| self.signed_in() && self.settings.is_none() && self.wifi.screen().is_none() && self.zones.ask.is_none())
    }

    /// The machine the picker is for.
    pub fn picked(&self) -> Option<&Machine> {
        match self.sheet()? {
            Sheet::Open { machine, .. } => self.machine(machine),
            Sheet::End(_) => None,
        }
    }

    /// Why the picker can't open the kind of session it is on now.
    pub fn refusal(&self) -> Option<String> {
        let machine = self.picked()?;
        let Some(Sheet::Open { kind, .. }) = self.sheet() else { return None };
        let name = machine.name();
        let offered = match kind {
            Kind::Terminal => machine.terminal().map_err(|why| format!("{name} has no terminals for Sunday: {why}.")),
            Kind::Game => match machine.sunshine() {
                Some(Ok(_)) => Ok(()),
                Some(Err(why)) => Err(format!("{name} can't stream games: {why}.")),
                None => Err(format!("{name}'s agent doesn't say whether it streams games.")),
            },
        };
        let place = Some((machine.id().to_owned(), *kind));
        match offered {
            _ if !machine.connected => Some(format!("{name} is offline.")),
            Err(why) => Some(why),
            Ok(()) if self.desk.free().is_none() && !self.desk.tiles().any(|(_, tile)| tile.open.place() == place) => Some(desk::ALL_IN_USE.to_owned()),
            Ok(()) => None,
        }
    }

    /// Which text field is on the screen.
    pub fn field(&self) -> Option<&'static str> {
        match (self.wifi.screen(), &self.phase) {
            (Some(Screen::Password(_)), _) => Some("password"),
            (Some(Screen::Name { .. }), _) => Some("network-name"),
            (Some(Screen::List), _) => None,
            (None, _) if self.zones.ask.is_some() => Some("time-zone"),
            (None, Phase::Server { .. }) => Some("server"),
            (None, Phase::Email { .. }) => Some("email"),
            (None, _) if self.shown_settings().is_some_and(|open| open.asking == Some(Question::Install)) => Some("install-word"),
            (None, _) => self.controls().contains(&Control::Field).then_some("account"),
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
                _ if self.lock.menu.is_some() => controls.first().copied(),
                _ if self.wifi.screen().is_some() => [Field, Networks, Cancel].into_iter().find(|c| controls.contains(c)),
                _ if self.zones.ask.is_some() => Some(Field),
                // A question starts on the way back, as the design has it.
                _ if self.shown_settings().is_some_and(|open| open.asking.is_some()) => Some(Cancel),
                _ if self.shown_settings().is_some() => controls.iter().copied().find(|c| matches!(c, Rows(_))).or(Some(Close)),
                Phase::Email { .. } | Phase::Server { checking: false, .. } => Some(Field),
                Phase::Key(_) => [ChooseNetwork, Retry].into_iter().find(|c| controls.contains(c)),
                Phase::Home { .. } if self.locked_screen() => controls.contains(&Retry).then_some(Retry),
                Phase::Home { .. } => {
                    let chosen = match self.sheet() {
                        Some(Sheet::Open { kind, .. }) => Some(Choice(*kind)),
                        _ => None,
                    };
                    chosen.into_iter().chain([Cancel, ChooseNetwork, Machines]).find(|c| controls.contains(c))
                }
                Phase::Starting | Phase::Server { .. } => None,
            };
        }
        self.settled = controls;
    }

    pub fn tick(&mut self, now: Now) {
        if let Some(outage) = &mut self.outage {
            outage.shown = outage.shown || now.steady.duration_since(outage.since) >= OUTAGE_AFTER;
        }
        self.wifi.tick(now.steady, OUTAGE_AFTER, !matches!(self.phase, Phase::Home { .. }));
        self.volume_until = self.volume_until.filter(|until| now.steady < *until);
        if self.shown_settings().is_some_and(|open| open.page == Page::Main) {
            self.reporting.look(now.steady);
        }
        self.settle();
        self.sound();
    }

    /// Whether to show the volume.
    pub fn volume_changed(&self) -> bool {
        self.volume_until.is_some()
    }

    /// What is heard about the network and the server. One cause is heard once: without a
    /// network, nothing is said of the server, nor of the sessions that go with it.
    fn sound(&mut self) {
        let no_network = self.wifi.no_network();
        if no_network && !self.sounded.no_network {
            self.cues.push(Cue::NetworkLost);
            self.sounded.no_network = true;
        } else if self.wifi.online() && (self.sounded.no_network || self.sounded.joined) {
            self.cues.push(Cue::NetworkThere);
            (self.sounded.no_network, self.sounded.joined) = (false, false);
        }
        if self.outage().is_some() && !self.trying && !self.sounded.no_server {
            self.cues.push(Cue::ServerLost);
            self.sounded.no_server = true;
        }
    }

    pub fn hear_battery(&mut self, news: crate::battery::News) {
        self.cues.extend(self.battery.hear(news));
    }

    /// Nobody waits for the server any more.
    fn forget_outage(&mut self) {
        self.outage = None;
        self.sounded.no_server = false;
    }

    /// Puts what the screen shows in order after a change.
    fn settle(&mut self) {
        // The machine or the account is gone that it was about. Behind the lock screen it waits.
        if matches!(self.desk.sheet, Some(Sheet::Open { .. })) && !self.locked_screen() && self.wifi.screen().is_none() && self.picked().is_none() {
            self.desk.sheet = None;
        }
        // Nobody waits for that work any more: pairing would go on until somebody typed the PIN.
        let waited = match &self.desk.sheet {
            Some(Sheet::Open { game, .. }) => game.job(),
            _ => None,
        };
        if self.waiting.is_some() && self.waiting != waited {
            let job = self.waiting.take().expect("checked");
            self.games.as_ref().expect("work was given to it").send(games::Command::Cancel(job));
        }
        self.waiting = waited;
        // Settings belong to whoever signed in, and only while they are in.
        if !matches!(self.phase, Phase::Home { .. }) {
            self.settings = None;
        }
        // Looking for gamepads is for as long as somebody sees what is found. One that is being
        // paired already goes on behind the lock screen.
        let adding = self.shown_settings().is_some_and(|open| open.page == Page::AddPad);
        self.pads.look(adding);
        if !self.settings.as_ref().is_some_and(|open| open.page == Page::AddPad) {
            self.pads.stop_pairing();
        }
        let code = matches!(&self.desk.sheet, Some(Sheet::Open { game: Game::Pairing { .. }, .. }));
        let pairing = code || (adding && self.pads.is_on());
        if std::mem::replace(&mut self.pairing, pairing) != pairing {
            self.lock.ask(Ask::Pairing(pairing));
        }
        if self.desk.sheet.is_none() && self.lock.menu.is_none() && self.zones.ask.is_none() && self.wifi.screen().is_none() && self.beneath.is_some() {
            self.focus = self.beneath.take();
        }
        // The rows stay where they are while the keyboard is among them.
        if self.focus != Some(Control::Machines)
            && self.sheet().is_none()
            && let Phase::Home { list: Some(list) } = &mut self.phase
        {
            list.machines.sort_by_cached_key(|m| (self.desk.standing(m), m.name().to_lowercase()));
        }
        self.settle_focus();
    }

    pub fn hear_sessions(&mut self, event: sessions::Event, now: Now) {
        let before: Vec<(u8, State)> = self.desk.tiles().map(|(slot, tile)| (slot, tile.state.clone())).collect();
        self.desk.hear(event);
        for (slot, state) in before {
            match (state, self.desk.tile(slot).map(|tile| &tile.state)) {
                (State::Connecting, Some(State::Connected)) => self.cues.push(Cue::SessionConnected),
                (State::Connected | State::Reconnecting { .. } | State::SignedOut { .. }, Some(State::Ended { .. })) if !self.wifi.no_network() => {
                    self.cues.push(Cue::SessionDropped);
                }
                _ => {}
            }
        }
        self.tick(now);
    }

    pub fn hear_wifi(&mut self, event: wifi::Event, now: Now) {
        let joining = self.wifi.joining();
        let answer = match &event {
            wifi::Event::Answer { result, .. } => Some(result.clone()),
            _ => None,
        };
        let back = self.wifi.hear(event, now.steady);
        match answer {
            // An answer to something older changes nothing.
            Some(_) if joining == self.wifi.joining() => {}
            Some(Ok(())) => self.sounded.joined = true,
            // That only asks for the password.
            Some(Err(JoinError::NeedsPassword)) | None => {}
            Some(Err(_)) => self.cues.push(Cue::JoinFailed),
        }
        // It didn't work, and the panel waits for something else to be typed.
        if joining && !self.wifi.joining() && self.wifi.screen().is_some() && self.field().is_some() {
            self.focus = Some(Control::Field);
        }
        self.network_changed(back, now);
    }

    pub fn hear_bluetooth(&mut self, event: bluetooth::Event, now: Now) {
        // The keyboard stays on the same gamepad when the list changes.
        let there = self.there();
        let on = |list: &[bluetooth::Pad], at: Option<usize>| at.and_then(|at| list.get(at)).map(|pad| pad.id.clone());
        let (mut pad, mut found) = (None, None);
        if let Some(open) = &self.settings {
            pad = match open.item(Group::Pads, there) {
                Item::Pad(at) => on(self.pads.paired(), Some(at)),
                _ => None,
            };
            found = on(self.pads.found(), (there.found > 0).then(|| open.index(Group::Found, there)));
        }
        let was_adding = pad.is_none();
        let paired = self.pads.hear(event);
        let there = self.there();
        let place = |list: &[bluetooth::Pad], id: &Option<String>| list.iter().position(|pad| Some(&pad.id) == id.as_ref());
        let (pad, found) = (place(self.pads.paired(), &pad), place(self.pads.found(), &found));
        let new = place(self.pads.paired(), &paired);
        if let Some(open) = &mut self.settings {
            match pad {
                Some(at) => open.keep(Group::Pads, at),
                None if was_adding => open.keep(Group::Pads, there.paired),
                None => open.beside = false,
            }
            if let Some(at) = found {
                open.keep(Group::Found, at);
            }
            if paired.is_some() && open.page == Page::AddPad {
                open.go(Page::Bluetooth);
                if let Some(at) = new {
                    open.at(Group::Pads, Item::Pad(at), there);
                }
                if self.focus.is_some() && self.shown_settings().is_some() {
                    self.focus = Some(Control::Rows(Group::Pads));
                }
            }
        }
        // The first one that is found is what somebody waits for.
        if there.found > 0 && self.focus == Some(Control::Close) && self.shown_settings().is_some_and(|open| open.page == Page::AddPad) && !self.settled.contains(&Control::Rows(Group::Found)) {
            self.focus = Some(Control::Rows(Group::Found));
        }
        self.tick(now);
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
            Event::Ready(handle) => {
                self.worker = Some(handle);
                if self.lock.is_locked() {
                    self.send(Command::Locked(true));
                }
            }
            Event::Logins(accounts) => self.desk.accounts = accounts,
            Event::Heard => self.unheard -= 1,
            Event::ReportSent(sent) => {
                self.report = match sent {
                    Ok(name) => Report::Sent { at: now.calendar, name },
                    Err(why) => Report::Failed(format!("The report wasn't sent: {why}.")),
                }
            }
            event if self.unheard == 0 => self.apply(event, now),
            event => log::debug!("out of date: {event:?}"),
        }
        self.tick(now);
    }

    fn apply(&mut self, event: Event, now: Now) {
        match event {
            Event::Ready(_) | Event::Logins(_) | Event::Heard | Event::ReportSent(_) => unreachable!("handled by hear"),
            Event::AskEmail { current, problem } => {
                // Asked by the person: they may be typing already.
                if problem.is_some() {
                    self.answered();
                } else if matches!(self.phase, Phase::Email { .. }) {
                    return;
                }
                self.phase = Phase::Email { typed: current, problem };
                if self.lock.is_open() {
                    self.lock.owned(false);
                }
            }
            Event::SigningIn { email } => {
                self.reporting.signed_out();
                match &self.phase {
                    // The same wait for a key, with a fresh challenge.
                    Phase::Key(key) if key.email == email && key.stopped.is_none() => {}
                    _ => self.phase = Phase::Key(KeyPhase { email, ..KeyPhase::default() }),
                }
            }
            Event::Unlocking { email } => {
                // The same person as before it was locked.
                self.email = Some(email.clone());
                self.trying = false;
                self.forget_outage();
                if !matches!(self.phase, Phase::Home { .. }) {
                    self.phase = Phase::Home { list: None };
                }
                self.lock.waits_for_key(email);
            }
            Event::Unlocked => self.lock.ask(Ask::Unlock),
            Event::Step(step) => {
                if !self.locked_screen() {
                    self.answered();
                }
                if let Some(key) = self.key() {
                    key.step = Some(step);
                    if step == Step::Checking {
                        key.unknown_key = false;
                        self.recovered = None;
                    }
                }
            }
            Event::UnknownKey => {
                if let Some(key) = self.key() {
                    key.unknown_key = true;
                    key.step = Some(Step::InsertKey);
                }
            }
            Event::Stopped(reason) => {
                self.answered();
                if matches!(self.phase, Phase::Key(_)) {
                    self.cues.push(Cue::SignInFailed);
                }
                if let Some(key) = self.key() {
                    key.stopped = Some(reason);
                }
            }
            Event::SignedIn { email } => {
                self.email = Some(email);
                if matches!(self.phase, Phase::Key(_)) {
                    self.cues.push(Cue::SignedIn);
                }
                if !matches!(self.phase, Phase::Home { .. }) {
                    self.phase = Phase::Home { list: None };
                }
                self.lock.owned(true);
            }
            Event::Machines(mut machines) => {
                self.answered();
                self.recovered = None;
                // As they are on the screen, and new ones last, until settle() orders them.
                let shown: Vec<&str> = self.machines().iter().map(Machine::id).collect();
                machines.sort_by_cached_key(|m| shown.iter().position(|id| *id == m.id()).unwrap_or(shown.len()));
                self.phase = Phase::Home { list: Some(List { machines, at: now.calendar }) };
                self.reporting.begin();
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

    /// What the screen says about the key it waits for.
    fn key(&mut self) -> Option<&mut KeyPhase> {
        let locked = self.lock.is_locked();
        match &mut self.phase {
            Phase::Key(key) => Some(key),
            Phase::Home { .. } if locked => Some(&mut self.lock.key),
            _ => None,
        }
    }

    pub fn hear_guard(&mut self, event: guard::Event, now: Now) {
        match event {
            guard::Event::Here(handle) => {
                self.lock.begin(handle);
                // It knows of no code yet.
                self.pairing = false;
            }
            guard::Event::Gone(why) => {
                if matches!(self.report, Report::Saving | Report::Collecting) {
                    self.report = Report::Failed(format!("Sunday's guard ended before it was done: {why}"));
                }
                if self.install.now == Installing::Running {
                    self.install.now = Installing::Failed(format!("Sunday's guard ended before it was done: {why}. The disk may be half written; install again."));
                }
                self.updates.guard_gone(&why);
                self.lock.gone(why);
            }
            guard::Event::Said(Say::Locked(locked)) => {
                let before = self.lock.is_locked();
                self.lock.set(locked);
                if locked {
                    self.cover();
                }
                // Also when nothing changed: the last thing the worker heard may have been that
                // the key was right, when there was no guard to unlock it.
                if (locked || before) && self.worker.is_some() {
                    self.send(Command::Locked(locked));
                }
            }
            // A second press puts the menu away.
            guard::Event::Said(Say::PowerButton) if self.lock.menu.is_some() => self.lock.menu = None,
            guard::Event::Said(Say::PowerButton) => self.open_menu(None),
            guard::Event::Said(Say::Failed { what, why }) => {
                // The key was right, and it is locked anyway. Another touch can try again.
                if self.lock.is_locked() && self.worker.is_some() {
                    self.send(Command::Locked(true));
                }
                self.lock.menu = None;
                self.settle();
                self.open_menu(Some(format!("Sunday can't {what}: {why}.")));
            }
            guard::Event::Said(Say::LocksAfter(seconds)) => self.lock.after = Some(seconds),
            guard::Event::Said(Say::SleepsAfter(after)) => self.lock.sleeps = Some(after),
            guard::Event::Said(Say::ReportSaved) => self.report = Report::Saved(now.calendar),
            guard::Event::Said(Say::ReportCollected) if self.report == Report::Collecting => {
                // Whoever asked may have signed out since.
                self.report = if self.email.is_some() && self.worker.is_some() {
                    self.send(Command::SendReport);
                    Report::Sending
                } else {
                    Report::None
                };
            }
            guard::Event::Said(Say::ReportCollected) => log::warn!("nobody here asked for a report to send"),
            guard::Event::Said(Say::ReportFailed(why)) => self.report = Report::Failed(why),
            guard::Event::Said(Say::Installed) => self.install.now = Installing::Done,
            guard::Event::Said(Say::InstallFailed(why)) => self.install.now = Installing::Failed(why),
            guard::Event::Said(Say::UpdateFailed(why)) => self.updates.failed(why),
            guard::Event::Said(Say::Volume(turn)) => {
                self.volume.turn(turn);
                self.volume_until = Some(now.steady + VOLUME_FOR);
            }
            // What was going on before it slept says nothing about now.
            guard::Event::Said(Say::Awake) if self.worker.is_some() => self.retry(),
            guard::Event::Said(Say::Awake) => {}
        }
        self.tick(now);
    }

    /// The device is locked, so whatever was open on the screen goes away. Only a picker that
    /// waits for a game is still there afterwards: somebody may be entering its code right now.
    fn cover(&mut self) {
        (self.lock.menu, self.zones.ask, self.beneath, self.focus) = (None, None, None, None);
        self.desk.sheet = self.desk.sheet.take().filter(|sheet| matches!(sheet, Sheet::Open { game, .. } if game.job().is_some()));
        while self.wifi.screen().is_some() && self.wifi.can_close() {
            self.wifi.back();
        }
    }

    fn open_menu(&mut self, problem: Option<String>) {
        // Only one thing at a time lies over the screen.
        if self.desk.sheet.take().is_some() {
            self.settle();
        }
        self.lock.menu = Some(Menu::Choose { problem });
        let first = self.controls()[0];
        self.lay_over(first);
    }

    /// Something for the guard, from the power menu.
    fn ask_guard(&mut self, ask: Ask) {
        match self.lock.gone_why() {
            Some(why) => self.lock.menu = Some(Menu::Choose { problem: Some(format!("Sunday can't do this now, because its guard isn't there: {why}.")) }),
            None => {
                self.lock.menu = None;
                self.lock.ask(ask);
            }
        }
    }

    /// Files with changes that are lost if the device is switched off.
    pub fn unsaved(&self) -> Vec<String> {
        self.desk.tiles().flat_map(|(_, tile)| tile.unsaved.iter().cloned()).collect()
    }

    fn leave(&mut self, way: Way) {
        if self.unsaved().is_empty() || self.lock.menu == Some(Menu::Sure(way)) {
            self.ask_guard(way.ask());
        } else {
            self.lock.menu = Some(Menu::Sure(way));
            self.focus = Some(Control::Cancel);
        }
    }

    /// Something answered, so an outage is over.
    fn answered(&mut self) {
        self.trying = false;
        if std::mem::take(&mut self.sounded.no_server) {
            self.cues.push(Cue::ServerBack);
        }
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
        } else if self.zones.ask.is_some() {
            self.zones.typed(text);
        } else if let Some(open) = self.settings.as_mut().filter(|open| open.asking == Some(Question::Install)) {
            open.typed = text;
        } else if let Phase::Email { typed, problem } | Phase::Server { typed, problem, checking: false } = &mut self.phase {
            *typed = text;
            *problem = None;
        } else if let Some(Sheet::Open { account, problem, .. }) = &mut self.desk.sheet {
            *account = text;
            *problem = None;
        }
        self.focus = Some(Control::Field);
    }

    fn retry(&mut self) {
        if let Some(key) = self.key() {
            key.stopped = None;
            key.step = None;
        }
        self.trying = true;
        self.send(Command::Retry);
    }

    /// Enter on a row of the list of networks, or a click.
    pub fn choose(&mut self, row: Row) {
        self.wifi.choose(row);
        self.settle();
    }

    /// The arrow keys, which only mean something in a list.
    pub fn step(&mut self, towards: Towards) {
        match self.focus {
            _ if matches!(self.lock.menu, Some(Menu::Choose { .. })) => match towards {
                Towards::Up | Towards::Down => self.move_focus(towards == Towards::Up),
                Towards::First => self.focus = self.controls().first().copied(),
                Towards::Last => self.focus = self.controls().last().copied(),
                Towards::Left | Towards::Right => {}
            },
            Some(Control::Networks) => self.wifi.step(match towards {
                Towards::Up => RowStep::Up,
                Towards::Down => RowStep::Down,
                Towards::First => RowStep::First,
                Towards::Last => RowStep::Last,
                Towards::Left | Towards::Right => return,
            }),
            Some(Control::Field) if self.zones.ask.is_some() && self.wifi.screen().is_none() => match towards {
                Towards::Up | Towards::Down => self.zones.step(towards == Towards::Down),
                // These are for the text.
                _ => {}
            },
            Some(Control::Rows(group)) => self.step_rows(group, towards),
            Some(Control::Apps) => {
                if let Some(Sheet::Open { game: Game::Apps { apps, at, .. }, .. }) = &mut self.desk.sheet {
                    let last = apps.len().saturating_sub(1);
                    *at = match towards {
                        Towards::Up => at.saturating_sub(1),
                        Towards::Down => (*at + 1).min(last),
                        Towards::First => 0,
                        Towards::Last => last,
                        Towards::Left | Towards::Right => *at,
                    };
                }
            }
            Some(Control::Sessions) => self.desk.step_tiles(towards),
            Some(Control::Machines) => {
                if let Phase::Home { list: Some(list) } = &self.phase {
                    self.desk.step_rows(towards, &list.machines);
                }
            }
            _ => {}
        }
    }

    /// Letters and digits that no field took.
    pub fn letters(&mut self, text: &str, now: Now) {
        match self.focus {
            Some(Control::Machines) => {
                if let Phase::Home { list: Some(list) } = &self.phase {
                    self.desk.letters(text, &list.machines, now.steady);
                }
            }
            // The number of a session type chooses it, and opens it if it is chosen.
            Some(_) if self.sheet().is_some() => {
                let choices: Vec<Control> = self.controls().into_iter().filter(|c| matches!(c, Control::Choice(_))).collect();
                let at = text.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                if let Some(choice) = at.and_then(|at| choices.get(at)) {
                    self.press(*choice);
                }
            }
            _ => {}
        }
    }

    /// Del.
    pub fn delete(&mut self) {
        if self.focus == Some(Control::Sessions) && self.desk.delete() {
            self.lay_over(Control::Cancel);
        }
        self.settle();
    }

    /// Something has opened over Home, and takes the keyboard there.
    fn lay_over(&mut self, focus: Control) {
        self.beneath = self.focus;
        self.focus = Some(focus);
    }

    /// Esc.
    pub fn back(&mut self) {
        let there = self.there();
        if self.lock.menu.take().is_some() {
        } else if self.wifi.screen().is_some() {
            self.wifi.back();
        } else if self.zones.ask.take().is_some() || self.desk.sheet.take().is_some() {
        } else if let Some(open) = &mut self.settings {
            if open.asking.take().is_some() {
                self.focus = Some(Control::Rows(Group::Account));
                return self.settle();
            }
            match open.page.up() {
                Some((page, group, item)) => {
                    open.go(page);
                    open.at(group, item, there);
                    self.focus = Some(Control::Rows(group));
                }
                None => {
                    self.settings = None;
                    self.focus = Some(Control::Settings);
                }
            }
        }
        self.settle();
    }

    /// The arrow keys in a group of settings.
    fn step_rows(&mut self, group: Group, towards: Towards) {
        let there = self.there();
        let Some(open) = &mut self.settings else { return };
        let to = match (open.item(group, there), towards) {
            (Item::Volume, Towards::Left) => return self.volume.set(self.volume.percent().saturating_sub(10)),
            (Item::Volume, Towards::Right) => return self.volume.set((self.volume.percent() + 10).min(100)),
            (Item::Volume, Towards::First) => return self.volume.set(0),
            (Item::Volume, Towards::Last) => return self.volume.set(100),
            (Item::Family(_) | Item::Pad(_) | Item::Report, Towards::Left | Towards::Right) => return open.beside = towards == Towards::Right,
            (_, Towards::Left | Towards::Right) => return,
            (_, Towards::Up) => settings::Step::Up,
            (_, Towards::Down) => settings::Step::Down,
            (_, Towards::First) => settings::Step::First,
            (_, Towards::Last) => settings::Step::Last,
        };
        open.step(group, to, there);
    }

    /// Enter or Space on a group of settings: what its row does.
    fn press_rows(&mut self, group: Group) {
        let there = self.there();
        let Some(open) = &mut self.settings else { return };
        match open.item(group, there) {
            Item::Wifi => {
                self.beneath = self.focus;
                self.wifi.open();
            }
            Item::Account => open.asking = Some(Question::SignOut),
            Item::Server if matches!(self.server, Some((_, Source::Device))) => open.asking = Some(Question::ChangeServer),
            // The image names it.
            Item::Server => {}
            Item::ShowDate => self.appearance.date = !self.appearance.date,
            Item::Hours24 => self.appearance.hours24 = !self.appearance.hours24,
            Item::Sound => {
                open.go(Page::Sound);
                self.focus = Some(Control::Rows(Group::Volume));
            }
            Item::About => {
                open.go(Page::About);
                self.focus = Some(Control::Close);
            }
            Item::Bluetooth => {
                self.pads.forget_problem();
                open.go(Page::Bluetooth);
                self.focus = Some(Control::Rows(Group::Bluetooth));
            }
            Item::BluetoothOn => self.pads.flip(),
            Item::Pad(at) => {
                let Some(pad) = self.pads.paired().get(at).cloned() else { return };
                let act = match pad.connected {
                    _ if open.beside => Act::Forget,
                    true => Act::Disconnect,
                    false => Act::Connect,
                };
                self.pads.act(act, pad);
            }
            Item::AddPad => {
                self.pads.forget_problem();
                open.go(Page::AddPad);
                self.focus = Some(if there.found > 0 { Control::Rows(Group::Found) } else { Control::Close });
            }
            Item::Found(at) => {
                if let Some(pad) = self.pads.found().get(at).cloned() {
                    self.pads.act(Act::Pair, pad);
                }
            }
            // Until the guard has said, there is nothing to change.
            Item::Lock => {
                if let (Some(seconds), Some(sleeps)) = (self.lock.after, self.lock.sleeps) {
                    open.go(Page::Lock);
                    open.at(Group::SleepTimes, Item::SleepAfter(sleeps), there);
                    open.at(Group::LockTimes, Item::LockAfter(seconds), there);
                    self.focus = Some(Control::Rows(Group::LockTimes));
                }
            }
            // It is chosen once the guard says so.
            Item::LockAfter(seconds) => self.lock.ask(Ask::LockAfter(seconds)),
            Item::SleepAfter(after) => self.lock.ask(Ask::SleepAfter(after)),
            Item::TimeZone => {
                self.zones.open();
                self.lay_over(Control::Field);
            }
            Item::Report if self.report.is_going_on() => {}
            Item::Report => {
                self.report = match self.lock.gone_why() {
                    Some(why) => Report::Failed(format!("Sunday's guard isn't there: {why}")),
                    None => {
                        let (ask, now) = if open.beside { (Ask::CollectReport, Report::Collecting) } else { (Ask::SaveReport, Report::Saving) };
                        self.lock.ask(ask);
                        now
                    }
                }
            }
            Item::Update => match self.updates.now() {
                updates::Now::Running(_) => {}
                updates::Now::Waiting(_) => self.leave(Way::Restart),
                updates::Now::Unchecked | updates::Now::Newest(_) | updates::Now::Failed(_) | updates::Now::Broken(_) => match self.lock.gone_why() {
                    Some(why) => self.updates.failed(format!("Sunday's guard isn't there: {why}")),
                    None => {
                        self.lock.ask(Ask::Update);
                        self.updates.ask();
                    }
                },
            },
            Item::Reporting => self.reporting.flip(),
            Item::Powerwash => open.asking = Some(Question::Powerwash),
            // Sunday is on the disk: it starts from there.
            Item::Install if self.install.now == Installing::Done => self.leave(Way::Restart),
            // One at a time, and only where there is a disk to install on.
            Item::Install if self.install.now == Installing::Running || self.install.target.is_err() => {}
            Item::Install => {
                open.asking = Some(Question::Install);
                open.typed.clear();
                self.focus = Some(Control::Field);
            }
            // The arrow keys move it.
            Item::Volume => {}
            Item::Family(family) if open.beside => self.samples.push(family.sample()),
            Item::Family(family) => self.families.flip(family),
        }
    }

    /// Ends what is open and asks for the same person's key again. "Use a different email" there
    /// is the way to somebody else.
    fn sign_out(&mut self) {
        let email = self.email.take().expect("somebody who signs out has signed in");
        self.end_everything();
        self.phase = Phase::Key(KeyPhase { email, ..KeyPhase::default() });
        self.send(Command::SignOut);
    }

    /// Signs out, ends the worker, and asks for the address with the old one in the field.
    fn change_server(&mut self) {
        let Some((server, Source::Device)) = &self.server else { unreachable!("only offered for a server the device asked for") };
        let typed = server.origin();
        self.email = None;
        self.end_everything();
        self.send(Command::Stop);
        // What it says from now on is about a server that is going.
        (self.worker, self.unheard, self.leave_server) = (None, 0, true);
        self.reporting.server_gone();
        if self.report == Report::Sending {
            self.report = Report::None;
        }
        self.phase = Phase::Server { typed, problem: None, checking: false };
    }

    /// What signing out does on the device: the sessions end, and nobody is in.
    fn end_everything(&mut self) {
        self.desk.close_all();
        self.desk.sheet = None;
        self.settings = None;
        self.lock.owned(false);
        self.forget_outage();
        (self.trying, self.recovered) = (false, None);
    }

    /// Where the keyboard is on a settings page, from 0 at the top to 1 at the bottom, so that
    /// the page can scroll there.
    pub fn settings_position(&self) -> f32 {
        let (Some(open), Some(Control::Rows(group))) = (self.shown_settings(), self.focus) else { return 0.0 };
        let there = self.there();
        let rows: Vec<(Group, Item)> = open.page.groups(there).into_iter().flat_map(|g| g.items(there).into_iter().map(move |i| (g, i))).collect();
        let at = rows.iter().position(|row| *row == (group, open.item(group, there))).expect("the keyboard is on a row of the page");
        at as f32 / rows.len().saturating_sub(1).max(1) as f32
    }

    /// Puts the keyboard on a row of the settings that are shown, if they have it.
    fn select(&mut self, item: Item) -> Option<Group> {
        let there = self.there();
        let group = self.shown_settings()?.group_of(item, there)?;
        self.settings.as_mut()?.at(group, item, there);
        self.focus = Some(Control::Rows(group));
        Some(group)
    }

    /// A click on a row of settings, which takes the keyboard there too.
    pub fn press_row(&mut self, item: Item) {
        if let Some(group) = self.select(item) {
            self.press(Control::Rows(group));
        }
    }

    /// A click on a Play button. It plays also while the family is off, to hear it first.
    pub fn play(&mut self, family: Family) {
        if self.select(Item::Family(family)).is_some()
            && let Some(open) = &mut self.settings
        {
            open.beside = true;
            self.samples.push(family.sample());
        }
    }

    /// A click on a gamepad's Forget button.
    pub fn forget_pad(&mut self, at: usize) {
        if let Some(group) = self.select(Item::Pad(at))
            && let Some(open) = &mut self.settings
        {
            open.beside = true;
            self.press(Control::Rows(group));
        }
    }

    /// A click on Send report.
    pub fn send_report(&mut self) {
        if let Some(group) = self.select(Item::Report)
            && let Some(open) = &mut self.settings
        {
            open.beside = true;
            self.press(Control::Rows(group));
        }
    }

    /// The volume slider, with the mouse.
    pub fn slide(&mut self, percent: u8) {
        if self.shown_settings().is_some_and(|open| open.page == Page::Sound) {
            self.volume.set(percent);
            self.focus = Some(Control::Rows(Group::Volume));
        }
    }

    /// Enter on something in Home's lists, or a click.
    pub fn press_in(&mut self, press: Press) {
        if self.sheet().is_some() || !self.lock.is_open() || self.lock.menu.is_some() {
            return;
        }
        match press {
            Press::Stop(stop) => self.desk.choose(stop),
            Press::Row(id) => {
                self.desk.at_row(&id, None);
                // Terminals first, as the design has them, if there are any.
                let kind = self.machine(&id).and_then(|machine| kinds(machine).first().copied()).unwrap_or(Kind::Terminal);
                self.pick(&id, kind, Control::Choice(kind));
            }
            Press::Button(id, RowButton::Account) => {
                self.desk.at_row(&id, Some(RowButton::Account));
                self.pick(&id, Kind::Terminal, Control::Field);
            }
            Press::Button(id, button @ (RowButton::Terminal | RowButton::Game)) => {
                self.desk.at_row(&id, Some(button));
                let kind = if button == RowButton::Game { Kind::Game } else { Kind::Terminal };
                match self.desk.on(&id, kind) {
                    OnMachine::Opening(slot) => self.desk.cancel(slot),
                    OnMachine::Running(slot) => self.desk.show(slot),
                    OnMachine::None | OnMachine::Failed(_) => match self.desk.accounts.get(&id).cloned() {
                        Some(account) if kind == Kind::Terminal && self.desk.free().is_some() => self.open(&id, account),
                        // A game is chosen first.
                        _ => self.pick(&id, kind, Control::Choice(kind)),
                    },
                }
            }
        }
        self.settle();
    }

    /// Asks which session to open on a machine, if any can be. The keyboard starts on `at`,
    /// or where something is missing.
    fn pick(&mut self, id: &str, kind: Kind, at: Control) {
        let Phase::Home { list: Some(list) } = &self.phase else { return };
        let Some(machine) = list.machines.iter().find(|m| m.id() == id && m.connected) else { return };
        if !self.desk.ready() || matches!(self.desk.on(id, kind), OnMachine::Opening(_)) {
            return;
        }
        let machine = machine.clone();
        self.desk.ask(&machine, kind);
        if kind == Kind::Game {
            self.look(false);
        }
        let controls = self.controls();
        let at = if kind == Kind::Terminal && !self.desk.accounts.contains_key(id) { Control::Field } else { at };
        self.lay_over(if controls.contains(&at) { at } else { controls[0] });
    }

    /// Asks what the picked machine offers to stream, pairing first if it comes to that, or
    /// `pair` asks for it.
    fn look(&mut self, pair: bool) {
        let Some(machine) = self.picked() else { return };
        let Some(Ok(sunshine)) = machine.sunshine() else { return };
        if !machine.connected || matches!(self.desk.game(machine.id()), OnMachine::Running(_)) {
            return;
        }
        let machine = machine.id().to_owned();
        let email = self.email.clone().expect("a machine is picked only by somebody signed in");
        self.jobs += 1;
        let (job, pin) = (self.jobs, moonlight::pin());
        self.games.as_ref().expect("the games thread is there before anybody signs in").send(games::Command::Look {
            job,
            machine,
            sunshine,
            email,
            pin: pin.clone(),
            pair,
        });
        if let Some(Sheet::Open { game, .. }) = &mut self.desk.sheet {
            *game = Game::Looking { job, pin };
        }
    }

    pub fn hear_games(&mut self, event: games::Event, now: Now) {
        let open = self.signed_in();
        let Some(Sheet::Open { game, .. }) = &mut self.desk.sheet else {
            if let games::Event::Ready(handle) = event {
                self.games = Some(handle);
            }
            return self.tick(now);
        };
        match event {
            games::Event::Ready(handle) => self.games = Some(handle),
            games::Event::Pairing(job) => {
                if let Game::Looking { job: waited, pin } = game
                    && *waited == job
                {
                    *game = Game::Pairing { job, pin: std::mem::take(pin) };
                }
            }
            games::Event::Apps { job, keys, result } => {
                if game.job() == Some(job) {
                    // It is done: there is nothing to cancel.
                    self.waiting = None;
                    *game = match result {
                        Ok(apps) => Game::Apps { keys, apps, at: 0 },
                        Err(games::Failed { why, was_paired }) => Game::Failed { why, was_paired },
                    };
                    // What there is to choose from is the next thing.
                    if open && matches!(game, Game::Apps { apps, .. } if !apps.is_empty()) && self.focus != Some(Control::Choice(Kind::Terminal)) {
                        self.focus = Some(Control::Apps);
                    }
                }
            }
        }
        self.tick(now);
    }

    /// A click on one of what a machine offers to stream: it is streamed.
    pub fn press_app(&mut self, index: usize) {
        if let Some(Sheet::Open { game: Game::Apps { apps, at, .. }, .. }) = &mut self.desk.sheet
            && index < apps.len()
        {
            *at = index;
            self.focus = Some(Control::Apps);
            self.press(Control::Open);
        }
    }

    fn open(&mut self, id: &str, account: String) {
        let Phase::Home { list: Some(list) } = &self.phase else { return };
        let Some(machine) = list.machines.iter().find(|m| m.id() == id) else { return };
        if !desk::can_open(machine) {
            return;
        }
        self.desk.open(machine, account.clone());
        if self.desk.accounts.insert(id.to_owned(), account.clone()).as_ref() != Some(&account) {
            self.send(Command::Login { machine: id.to_owned(), account });
        }
    }

    /// The picker's main button.
    fn open_picked(&mut self) {
        let Some(Sheet::Open { machine, kind, account, game, .. }) = self.desk.sheet.clone() else { return };
        if let OnMachine::Running(slot) = self.desk.on(&machine, kind) {
            self.desk.sheet = None;
            return self.desk.show(slot);
        }
        if kind == Kind::Game {
            let Game::Apps { keys, apps, at } = game else { return };
            let Some(picked) = self.picked() else { return };
            let Some(Ok(sunshine)) = picked.sunshine() else { return };
            let stream = Stream { machine: machine.clone(), name: picked.name().to_owned(), sunshine, app: apps[at].clone(), keys };
            self.desk.sheet = None;
            return self.desk.open_game(stream);
        }
        let account = account.trim().to_owned();
        if account.is_empty() {
            if let Some(Sheet::Open { problem, .. }) = &mut self.desk.sheet {
                *problem = Some("Enter the account's name.".to_owned());
            }
            self.focus = Some(Control::Field);
            return;
        }
        self.desk.sheet = None;
        self.open(&machine, account);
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
            Control::Sessions => self.press_in(Press::Stop(self.desk.stop())),
            Control::Machines => {
                if let Some((machine, button)) = self.desk.row(self.machines()) {
                    let id = machine.id().to_owned();
                    self.press_in(match button {
                        Some(button) => Press::Button(id, button),
                        None => Press::Row(id),
                    });
                }
            }
            // The chosen one opens; another is chosen.
            Control::Choice(kind) => match &mut self.desk.sheet {
                Some(Sheet::Open { kind: chosen, .. }) if *chosen == kind => self.open_picked(),
                Some(Sheet::Open { kind: chosen, game, problem, .. }) => {
                    (*chosen, *game, *problem) = (kind, Game::None, None);
                    if kind == Kind::Game {
                        self.look(false);
                    }
                    self.focus = Some(Control::Choice(kind));
                }
                _ => {}
            },
            Control::Open | Control::Apps => self.open_picked(),
            Control::PairAgain => self.look(true),
            Control::Retry if self.sheet().is_some() => self.look(false),
            Control::EndSession => {
                if let Some(Sheet::End(slot)) = self.desk.sheet.take() {
                    self.desk.end(slot);
                }
            }
            Control::ShowSession if self.lock.menu.take().is_some() => {
                if let Some((slot, _)) = self.desk.tiles().find(|(_, tile)| !tile.unsaved.is_empty()) {
                    self.desk.show(slot);
                }
            }
            Control::ShowSession => {
                if let Some(Sheet::End(slot)) = self.desk.sheet.take() {
                    self.desk.show(slot);
                }
            }
            Control::Cancel | Control::Close => return self.back(),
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
            Control::Continue if let Phase::Server { typed, problem, checking } = &mut self.phase => match Server::typed(typed) {
                Ok(server) => {
                    *checking = true;
                    self.check = Some(server);
                }
                Err(why) => {
                    *problem = Some(why);
                    self.focus = Some(Control::Field);
                }
            },
            Control::Continue => {
                let Phase::Email { typed, problem } = &mut self.phase else { unreachable!("only offered with the field") };
                let email = typed.trim().to_owned();
                if email.is_empty() {
                    *problem = Some("Enter your email.".to_owned());
                    self.focus = Some(Control::Field);
                    return;
                }
                self.phase = Phase::Key(KeyPhase { email: email.clone(), ..KeyPhase::default() });
                if self.lock.is_locked() {
                    // Nobody has shown that these are theirs, and now nobody can.
                    self.desk.close_all();
                }
                self.lock.forget_key();
                self.send(Command::Email(email));
            }
            Control::ChangeEmail => {
                let Phase::Key(key) = &mut self.phase else { unreachable!("only offered while signing in") };
                self.phase = Phase::Email { typed: std::mem::take(&mut key.email), problem: None };
                self.send(Command::ChangeEmail);
            }
            Control::Retry => self.retry(),
            Control::Clock => {
                self.zones.open();
                self.lay_over(Control::Field);
            }
            Control::Confirm => match self.settings.as_ref().and_then(|open| open.asking) {
                Some(Question::SignOut) => self.sign_out(),
                Some(Question::ChangeServer) => self.change_server(),
                // The guard asks for it and restarts. Whether anything is erased is asked at the
                // keyboard then (D15).
                Some(Question::Powerwash) => {
                    if let Some(open) = &mut self.settings {
                        open.asking = None;
                    }
                    self.focus = Some(Control::Rows(Group::Device));
                    self.ask_guard(Ask::Powerwash);
                }
                // Nothing is erased until the word is typed.
                Some(Question::Install) if !self.settings.as_ref().is_some_and(|open| install::confirmed(&open.typed)) => {}
                Some(Question::Install) => {
                    if let Some(open) = &mut self.settings {
                        open.asking = None;
                        open.typed.clear();
                    }
                    self.focus = Some(Control::Rows(Group::Device));
                    self.install.now = match self.lock.gone_why() {
                        Some(why) => Installing::Failed(format!("Sunday's guard isn't there: {why}")),
                        None => {
                            self.lock.ask(Ask::Install);
                            Installing::Running
                        }
                    };
                }
                None => unreachable!("only offered with a question"),
            },
            Control::Settings => {
                self.settings = Some(Open::default());
                self.focus = None;
            }
            Control::Rows(group) => self.press_rows(group),
            Control::Power => self.open_menu(None),
            Control::LockNow => self.ask_guard(Ask::Lock),
            Control::Sleep => self.ask_guard(Ask::Sleep),
            Control::Restart => self.leave(Way::Restart),
            Control::PowerOff => self.leave(Way::PowerOff),
            Control::Anyway => {
                if let Some(Menu::Sure(way)) = self.lock.menu {
                    self.leave(way);
                }
            }
            Control::Anew => {
                let email = self.lock.key.email.clone();
                self.phase = Phase::Key(KeyPhase { email, ..KeyPhase::default() });
                self.send(Command::Anew(true));
            }
            Control::Known => {
                self.phase = Phase::Home { list: None };
                self.forget_outage();
                self.send(Command::Anew(false));
            }
        }
        self.settle();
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
        self.settle();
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
    use crate::session::{Open, Report};
    use crate::worker::test_handle;

    fn now() -> Now {
        Now { steady: Instant::now(), calendar: "2026-12-12T14:02:00Z".parse().unwrap() }
    }

    fn later(now: Now, seconds: u64) -> Now {
        Now { steady: now.steady + Duration::from_secs(seconds), ..now }
    }

    fn model() -> (Model, std::sync::mpsc::Receiver<Command>) {
        let (handle, commands) = test_handle();
        let mut m = Model::new(Zones::default(), Volume::default(), Appearance::default(), Families::default());
        m.hear(Event::Ready(handle), now());
        said(&mut m, Say::Locked(false));
        (m, commands)
    }

    fn said(m: &mut Model, words: Say) {
        m.hear_guard(guard::Event::Said(words), now());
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

    fn heard(m: &mut Model) -> Vec<Cue> {
        std::mem::take(&mut m.cues)
    }

    #[test]
    fn the_server_is_heard_to_go_and_come_back() {
        let (mut m, _commands) = model();
        let t = now();
        m.hear(signing_in(), t);
        m.hear(Event::Trying, t);
        m.hear(failed(), t);
        assert_eq!(heard(&mut m), []);
        m.tick(later(t, 16));
        assert_eq!(heard(&mut m), [Cue::ServerLost]);
        m.hear(Event::Trying, later(t, 17));
        m.hear(failed(), later(t, 18));
        assert_eq!(heard(&mut m), [], "more of the same");
        m.hear(Event::Step(Step::InsertKey), later(t, 20));
        assert_eq!(heard(&mut m), [Cue::ServerBack]);
        m.hear(Event::Stopped("declined".into()), later(t, 21));
        m.hear(signing_in(), later(t, 22));
        m.hear(Event::SignedIn { email: "sam@example.com".into() }, later(t, 23));
        assert_eq!(heard(&mut m), [Cue::SignInFailed, Cue::SignedIn]);
        m.hear(Event::SignedIn { email: "sam@example.com".into() }, later(t, 24));
        assert_eq!(heard(&mut m), [], "it was signed in");
    }

    #[test]
    fn a_short_silence_of_the_server_is_not_heard() {
        let (mut m, _commands) = model();
        let t = now();
        m.hear(signing_in(), t);
        m.hear(Event::Trying, t);
        m.hear(failed(), t);
        m.hear(Event::Step(Step::InsertKey), later(t, 3));
        assert_eq!(heard(&mut m), []);
    }

    #[test]
    fn the_volume_keys_show_the_volume_for_a_moment() {
        let (mut m, _commands) = model();
        let t = now();
        assert!(!m.volume_changed());
        m.hear_guard(guard::Event::Said(Say::Volume(sunday_guard::Turn::Up)), t);
        assert_eq!(m.volume.level(), Some(0.6));
        assert!(m.volume_changed());
        m.tick(later(t, 1));
        assert!(m.volume_changed());
        m.tick(later(t, 2));
        assert!(!m.volume_changed());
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
        m.hear(Event::SignedIn { email: "sam@example.com".into() }, t);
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
        assert_eq!(m.controls(), [Control::Clock, Control::Power, Control::ChangeEmail]);

        m.tick(later(start, 15));
        assert!(m.outage().is_some());
        assert_eq!(m.focus, Some(Control::Retry));

        // While it tries again there is nothing to retry.
        m.hear(Event::Trying, later(start, 16));
        assert_eq!(m.controls(), [Control::Clock, Control::Power, Control::ChangeEmail]);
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
            (false, Control::Clock),
            (false, Control::Power),
            (false, Control::Field),
            (true, Control::Power),
            (true, Control::Clock),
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
        assert_eq!(m.focus, Some(Control::Clock));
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
        assert_eq!((m.controls(), m.focus), (vec![Control::Power, Control::Networks], Some(Control::Networks)));

        m.activate();
        assert_eq!((m.field(), m.focus), (Some("password"), Some(Control::Field)));
        m.typed("correct horse".into());
        m.move_focus(false);
        m.activate();
        assert_eq!(m.focus, Some(Control::Show), "the keyboard stays on the button");
        m.press(Control::Continue);
        assert_eq!((m.controls(), m.focus), (vec![Control::Power, Control::Cancel], Some(Control::Cancel)));
        assert!(commands.try_recv().is_err(), "nothing to retry yet");

        // Sign-in goes on at once, without the wait it was in.
        m.hear_wifi(wifi::Event::Answer { number: 1, result: Ok(()) }, t);
        assert_eq!(heard(&mut m), []);
        wifi_state(&mut m, &[bramble(wifi::Link::Online)], t);
        assert_eq!(heard(&mut m), [Cue::NetworkThere]);
        assert_eq!(m.wifi.screen(), None);
        assert!(matches!(commands.try_recv(), Ok(Command::Retry)));
        assert_eq!(m.controls(), [Control::Network, Control::Clock, Control::Power, Control::ChangeEmail]);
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
        assert_eq!(heard(&mut m), [Cue::JoinFailed]);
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
        assert_eq!(heard(&mut m), [Cue::NetworkLost], "and nothing of the server");
        assert_eq!(m.focus, Some(Control::ChooseNetwork));
        m.activate();
        assert_eq!(m.wifi.screen(), Some(&Screen::List));
        m.back();
        assert_eq!((m.wifi.screen(), m.focus), (None, Some(Control::ChooseNetwork)));

        // It is back. Only when the server still doesn't answer is there more to hear.
        wifi_state(&mut m, &[bramble(wifi::Link::Online)], later(t, 30));
        assert_eq!(heard(&mut m), [Cue::NetworkThere]);
        for event in [Event::Heard, Event::Trying, failed()] {
            m.hear(event, later(t, 31));
        }
        assert_eq!(heard(&mut m), [Cue::ServerLost]);
    }

    fn home(ids: &[&str]) -> (Model, std::sync::mpsc::Receiver<Command>, std::sync::mpsc::Receiver<sessions::Command>) {
        let (mut m, commands) = model();
        let t = now();
        m.hear(Event::SignedIn { email: "sam@example.com".into() }, t);
        let (handle, sessions) = sessions::test_handle();
        m.hear_sessions(sessions::Event::Ready { handle, running: vec![] }, t);
        m.hear(Event::Machines(ids.iter().map(|id| desk::tests::machine(id)).collect()), t);
        (m, commands, sessions)
    }

    fn names(m: &Model) -> Vec<&str> {
        m.machines().iter().map(Machine::name).collect()
    }

    fn connected(m: &mut Model, slot: u8, id: &str) {
        let report = desk::tests::report(id, Some(1), crate::session::State::Connected);
        m.hear_sessions(sessions::Event::Report { slot, report }, now());
    }

    #[test]
    fn a_session_is_heard_to_begin_and_to_break_off() {
        use crate::session::State;
        let (mut m, _commands, _sessions) = home(&["studio"]);
        let mut says = |state| {
            m.hear_sessions(sessions::Event::Report { slot: 2, report: desk::tests::report("studio", Some(1), state) }, now());
            heard(&mut m)
        };
        assert_eq!(says(State::Connected), [], "it ran before Home was started");
        assert_eq!(says(State::Reconnecting { since: 5, why: "no answer".into() }), []);
        assert_eq!(says(State::Connected), []);
        assert_eq!(says(State::Ended { why: "studio closed it".into() }), [Cue::SessionDropped]);
        assert_eq!(says(State::Connecting), []);
        assert_eq!(says(State::Connected), [Cue::SessionConnected]);
        m.hear_sessions(sessions::Event::Report { slot: 2, report: desk::tests::report("studio", Some(1), State::Finished) }, now());
        m.hear_sessions(sessions::Event::Gone(2), now());
        assert_eq!(heard(&mut m), [], "the person ended it");
    }

    #[test]
    fn asks_for_the_server_until_one_answers() {
        let mut m = Model::new(Zones::default(), Volume::default(), Appearance::default(), Families::default());
        said(&mut m, Say::Locked(false));
        m.ask_server(None);
        assert_eq!((m.controls(), m.focus, m.field()), (vec![Control::Clock, Control::Power, Control::Field, Control::Continue], Some(Control::Field), Some("server")));
        let problem = |m: &Model| match &m.phase {
            Phase::Server { problem, .. } => problem.clone(),
            other => panic!("{other:?}"),
        };

        m.press(Control::Continue);
        assert_eq!(problem(&m).as_deref(), Some("Enter your server's address."));
        assert!(m.check.is_none());
        m.typed("machines.example.com/login".into());
        m.press(Control::Continue);
        assert_eq!(problem(&m).as_deref(), Some("Only the server's address: leave out what comes after it."));

        m.typed(" machines.example.com ".into());
        m.press(Control::Continue);
        assert_eq!(m.check.take().map(|s| s.origin().to_owned()).as_deref(), Some("https://machines.example.com"));
        assert_eq!((m.controls(), m.focus), (vec![Control::Clock, Control::Power], None), "only the bar while it is checked");
        m.typed("elsewhere.example.com".into());
        assert!(matches!(&m.phase, Phase::Server { typed, checking: true, .. } if typed == " machines.example.com "));

        m.server_checked(Err("machines.example.com doesn't look like a Sunday server: expected the login page, got 404.".into()));
        assert!(problem(&m).is_some_and(|p| p.contains("got 404")));
        assert_eq!(m.focus, Some(Control::Field), "the field is back to be corrected");

        m.press(Control::Continue);
        assert!(m.check.take().is_some());
        m.server_checked(Ok(()));
        assert!(matches!(m.phase, Phase::Starting));
    }

    #[test]
    fn asks_for_the_account_once() {
        let (mut m, commands, sessions) = home(&["attic", "studio"]);
        assert_eq!((m.controls(), m.focus), (vec![Control::Clock, Control::Settings, Control::Power, Control::Sessions, Control::Machines], Some(Control::Machines)));
        m.step(Towards::Down);
        m.activate();
        assert_eq!((m.controls(), m.focus), (vec![Control::Choice(Kind::Terminal), Control::Field, Control::Open], Some(Control::Field)));
        assert_eq!(m.field(), Some("account"));

        m.press(Control::Open);
        assert!(matches!(m.sheet(), Some(Sheet::Open { problem: Some(_), .. })), "an empty one stays");
        m.typed(" ada ".into());
        m.press(Control::Open);
        let Ok(sessions::Command::Open { slot: 2, open }) = sessions.try_recv() else { panic!("{:?}", m.sheet()) };
        let open = desk::tests::login(open);
        assert_eq!((open.machine.as_str(), open.user.as_str()), ("studio", "ada"));
        assert!(matches!(commands.try_recv(), Ok(Command::Login { machine, account }) if machine == "studio" && account == "ada"));
        assert_eq!((m.sheet(), m.focus), (None, Some(Control::Machines)), "the keyboard is back on the row");

        // Its button cancels until it runs, then shows it.
        m.step(Towards::Right);
        m.activate();
        assert!(matches!(sessions.try_recv(), Ok(sessions::Command::Tell { slot: 2, order: crate::session::Order::Close })));
        connected(&mut m, 2, "studio");
        m.activate();
        assert_eq!(sessions.try_recv(), Ok(sessions::Command::Show(2)));

        // Next time the button opens it at once, and the row still asks.
        m.hear_sessions(sessions::Event::Report { slot: 2, report: desk::tests::report("studio", Some(1), crate::session::State::Finished) }, now());
        m.hear_sessions(sessions::Event::Gone(2), now());
        m.step(Towards::Left);
        m.step(Towards::Left);
        m.activate();
        assert_eq!(m.focus, Some(Control::Choice(Kind::Terminal)));
        assert!(matches!(m.sheet(), Some(Sheet::Open { account, .. }) if account == "ada"));
        m.back();
        assert_eq!((m.sheet(), m.focus), (None, Some(Control::Machines)));
        m.step(Towards::Right);
        m.step(Towards::Right);
        m.activate();
        assert!(matches!(sessions.try_recv(), Ok(sessions::Command::Open { slot: 2, .. })));
        assert!(commands.try_recv().is_err(), "nothing new to remember");
    }

    #[test]
    fn the_account_can_be_changed_after_a_failure() {
        let (mut m, commands, sessions) = home(&["studio"]);
        m.desk.accounts.insert("studio".into(), "ada".into());
        m.press_in(Press::Button("studio".into(), RowButton::Terminal));
        assert!(matches!(sessions.try_recv(), Ok(sessions::Command::Open { open, .. }) if desk::tests::login(open.clone()).user == "ada"));
        let failed = crate::session::State::Failed { why: "no answer".into() };
        m.hear_sessions(sessions::Event::Report { slot: 2, report: desk::tests::report("studio", None, failed) }, now());
        m.hear_sessions(sessions::Event::Gone(2), now());

        m.press_in(Press::Button("studio".into(), RowButton::Account));
        assert_eq!(m.focus, Some(Control::Field));
        assert!(matches!(m.sheet(), Some(Sheet::Open { account, .. }) if account == "ada"), "it is there to change");
        m.typed("root".into());
        m.press(Control::Open);
        assert!(matches!(sessions.try_recv(), Ok(sessions::Command::Open { open, .. }) if desk::tests::login(open.clone()).user == "root"));
        assert!(matches!(commands.try_recv(), Ok(Command::Login { account, .. }) if account == "root"));
    }

    /// A machine with Sunshine and no terminals, as a Windows machine is.
    fn streams(id: &str, login: bool) -> Machine {
        let sunshine = serde_json::json!({"state": "enabled", "meta": {"address": "192.168.1.20", "port": 47989}});
        let login = if login { serde_json::json!({"state": "enabled"}) } else { serde_json::json!({"state": "unavailable", "detail": "not on Windows"}) };
        let json = serde_json::json!({"clientId": id, "connected": true, "lastPong": 0, "capabilities": {"login": login, "sunshine": sunshine}});
        serde_json::from_value(json).unwrap()
    }

    fn gaming(machine: Machine) -> (Model, std::sync::mpsc::Receiver<sessions::Command>, std::sync::mpsc::Receiver<games::Command>) {
        let (mut m, _commands, sessions) = home(&[]);
        let (handle, games) = games::test_handle();
        m.hear_games(games::Event::Ready(handle), now());
        m.hear(Event::Machines(vec![machine]), now());
        (m, sessions, games)
    }

    fn looked(games: &std::sync::mpsc::Receiver<games::Command>) -> (u64, String, bool) {
        match games.try_recv() {
            Ok(games::Command::Look { job, machine, email, pin, pair, .. }) => {
                assert_eq!((machine.as_str(), email.as_str(), pin.len()), ("studio", "sam@example.com", 4));
                (job, pin, pair)
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_game_is_paired_for_then_chosen() {
        let (mut m, sessions, games) = gaming(streams("studio", false));
        assert_eq!(m.desk.buttons(&m.machines()[0]), [RowButton::Game], "no terminals there");
        m.press_in(Press::Button("studio".into(), RowButton::Game));
        let (job, pin, pair) = looked(&games);
        assert!(!pair);
        assert_eq!((m.controls(), m.focus), (vec![Control::Choice(Kind::Game), Control::Cancel], Some(Control::Choice(Kind::Game))));
        m.hear_games(games::Event::Pairing(job), now());
        assert!(matches!(m.sheet(), Some(Sheet::Open { game: Game::Pairing { pin: shown, .. }, .. }) if *shown == pin));

        // What is said of work given up changes nothing.
        m.hear_games(games::Event::Apps { job: job + 1, keys: "/k".into(), result: Ok(vec![]) }, now());
        assert!(matches!(m.sheet(), Some(Sheet::Open { game: Game::Pairing { .. }, .. })));

        let apps = vec!["Desktop".to_owned(), "Steam Big Picture".to_owned()];
        m.hear_games(games::Event::Apps { job, keys: "/k".into(), result: Ok(apps) }, now());
        assert_eq!((m.controls(), m.focus), (vec![Control::Choice(Kind::Game), Control::Apps, Control::Open], Some(Control::Apps)));
        m.step(Towards::Down);
        m.step(Towards::Down);
        m.activate();
        let Ok(sessions::Command::Open { slot: 2, open: Open::Game(stream) }) = sessions.try_recv() else { panic!("{:?}", m.sheet()) };
        assert_eq!((stream.app.as_str(), stream.keys.to_str(), stream.sunshine.port), ("Steam Big Picture", Some("/k"), 47989));
        assert_eq!(m.sheet(), None);
        assert!(games.try_recv().is_err(), "nothing was waited for");

        // Once it runs, the button shows it.
        let report = Report { open: Open::Game(stream), started: Some(1), state: crate::session::State::Connected, unsaved: Vec::new() };
        m.hear_sessions(sessions::Event::Report { slot: 2, report }, now());
        m.press_in(Press::Button("studio".into(), RowButton::Game));
        assert_eq!(sessions.try_recv(), Ok(sessions::Command::Show(2)));
    }

    #[test]
    fn pairing_stops_with_the_picker() {
        let (mut m, _sessions, games) = gaming(streams("studio", false));
        m.press_in(Press::Row("studio".into()));
        let (job, ..) = looked(&games);
        m.hear_games(games::Event::Pairing(job), now());
        m.back();
        assert_eq!(games.try_recv(), Ok(games::Command::Cancel(job)));

        // Sunshine has forgotten this device: it can pair again.
        m.press_in(Press::Row("studio".into()));
        let (job, ..) = looked(&games);
        let failed = games::Failed { why: "You must pair with the PC first".into(), was_paired: true };
        m.hear_games(games::Event::Apps { job, keys: "/k".into(), result: Err(failed) }, now());
        assert_eq!(m.controls(), [Control::Choice(Kind::Game), Control::PairAgain, Control::Retry]);
        m.press(Control::PairAgain);
        assert!(looked(&games).2, "pairing is asked for");
        m.press(Control::Cancel);
        assert!(matches!(games.try_recv(), Ok(games::Command::Cancel(_))));
        assert_eq!(m.sheet(), None);
    }

    #[test]
    fn a_pairing_outlives_the_lock() {
        let (mut m, _sessions, games) = gaming(streams("studio", false));
        let (worker, _commands) = test_handle();
        m.hear(Event::Ready(worker), now());
        let (handle, asked) = guard::test_handle();
        m.hear_guard(guard::Event::Here(handle), now());
        assert_eq!(asked.try_recv(), Ok(Ask::Owned(true)));
        m.press_in(Press::Button("studio".into(), RowButton::Game));
        let (job, pin, _) = looked(&games);
        assert!(asked.try_recv().is_err(), "there is no code yet");
        m.hear_games(games::Event::Pairing(job), now());
        assert_eq!(asked.try_recv(), Ok(Ask::Pairing(true)));

        // A guard that was started again hears it again.
        let (handle, asked) = guard::test_handle();
        m.hear_guard(guard::Event::Here(handle), now());
        assert_eq!((asked.try_recv(), asked.try_recv()), (Ok(Ask::Owned(true)), Ok(Ask::Pairing(true))));

        said(&mut m, Say::Locked(true));
        assert_eq!((m.sheet(), m.focus), (None, None), "the lock screen doesn't show it");
        assert!(games.try_recv().is_err(), "it goes on");
        said(&mut m, Say::Locked(false));
        assert!(matches!(m.sheet(), Some(Sheet::Open { game: Game::Pairing { pin: shown, .. }, .. }) if *shown == pin), "the same code");
        assert_eq!(m.focus, Some(Control::Choice(Kind::Game)));

        // The code is entered while it is locked.
        said(&mut m, Say::Locked(true));
        m.hear_games(games::Event::Apps { job, keys: "/k".into(), result: Ok(vec!["Desktop".into()]) }, now());
        assert_eq!((asked.try_recv(), m.focus), (Ok(Ask::Pairing(false)), None));
        said(&mut m, Say::Locked(false));
        assert!(matches!(m.sheet(), Some(Sheet::Open { game: Game::Apps { .. }, .. })));
    }

    #[test]
    fn a_pairing_ends_with_who_asked_for_it() {
        let (mut m, _sessions, games) = gaming(streams("studio", false));
        let (worker, _commands) = test_handle();
        m.hear(Event::Ready(worker), now());
        m.press_in(Press::Button("studio".into(), RowButton::Game));
        let (job, ..) = looked(&games);
        m.hear_games(games::Event::Pairing(job), now());
        said(&mut m, Say::Locked(true));
        assert!(games.try_recv().is_err());
        // Somebody else signs in to unlock it.
        m.phase = Phase::Email { typed: String::new(), problem: None };
        m.tick(now());
        assert_eq!(games.try_recv(), Ok(games::Command::Cancel(job)));
        assert_eq!(m.desk.sheet, None);
    }

    #[test]
    fn a_machine_with_both_offers_both() {
        let (mut m, _sessions, games) = gaming(streams("studio", true));
        assert_eq!(m.desk.buttons(&m.machines()[0]), [RowButton::Terminal, RowButton::Game]);
        m.press_in(Press::Row("studio".into()));
        assert_eq!(m.controls(), [Control::Choice(Kind::Terminal), Control::Choice(Kind::Game), Control::Field, Control::Open]);
        assert!(games.try_recv().is_err(), "terminals come first");
        m.move_focus(true);
        m.letters("2", now());
        let (job, ..) = looked(&games);
        assert!(matches!(m.sheet(), Some(Sheet::Open { kind: Kind::Game, .. })));
        m.letters("1", now());
        assert_eq!(games.try_recv(), Ok(games::Command::Cancel(job)));
        assert_eq!(m.controls(), [Control::Choice(Kind::Terminal), Control::Choice(Kind::Game), Control::Field, Control::Open]);
    }

    #[test]
    fn a_number_opens() {
        let (mut m, _commands, sessions) = home(&["studio"]);
        m.desk.accounts.insert("studio".into(), "ada".into());
        m.activate();
        m.letters("1", now());
        assert!(matches!(sessions.try_recv(), Ok(sessions::Command::Open { .. })));
    }

    #[test]
    fn rows_stay_while_the_keyboard_is_among_them() {
        let (mut m, _commands, _sessions) = home(&["attic", "studio"]);
        connected(&mut m, 2, "studio");
        m.hear(Event::Machines(["annex", "studio", "attic"].map(desk::tests::machine).into()), now());
        assert_eq!(names(&m), ["attic", "studio", "annex"]);
        m.move_focus(false);
        assert_eq!((m.focus, names(&m)), (Some(Control::Clock), vec!["studio", "annex", "attic"]));
    }

    #[test]
    fn asks_before_it_ends_one() {
        let (mut m, _commands, sessions) = home(&["studio"]);
        connected(&mut m, 2, "studio");
        m.move_focus(true);
        m.step(Towards::Right);
        m.delete();
        assert_eq!(m.sheet(), None, "Rebase doesn't run");
        m.step(Towards::Right);
        m.delete();
        assert_eq!((m.controls(), m.focus), (vec![Control::Cancel, Control::EndSession], Some(Control::Cancel)));
        m.activate();
        assert_eq!((m.sheet(), m.focus), (None, Some(Control::Sessions)));
        assert!(sessions.try_recv().is_err());

        m.delete();
        m.press(Control::EndSession);
        assert!(matches!(sessions.try_recv(), Ok(sessions::Command::Tell { slot: 2, order: crate::session::Order::End })));
        assert_eq!((m.sheet(), m.focus), (None, Some(Control::Sessions)));

        // It ends by itself while the question is there.
        m.delete();
        m.hear_sessions(sessions::Event::Gone(2), now());
        assert_eq!((m.sheet(), m.focus), (None, Some(Control::Sessions)));
    }

    #[test]
    fn what_would_be_lost_can_be_seen_first() {
        let (mut m, _commands, sessions) = home(&["studio"]);
        let says = |m: &mut Model, unsaved: &[&str]| {
            let unsaved = unsaved.iter().map(|name| (*name).to_owned()).collect();
            let report = Report { open: Open::Rebase, started: Some(1), state: crate::session::State::Connected, unsaved };
            m.hear_sessions(sessions::Event::Report { slot: 2, report }, now());
        };
        says(&mut m, &["a.txt"]);
        m.move_focus(true);
        m.step(Towards::Right);
        m.delete();
        assert_eq!((m.controls(), m.focus), (vec![Control::Cancel, Control::EndSession, Control::ShowSession], Some(Control::Cancel)));
        m.move_focus(true);
        m.activate();
        assert!(matches!(sessions.try_recv(), Ok(sessions::Command::Show(2))));
        assert_eq!((m.sheet(), m.focus), (None, Some(Control::Sessions)));
        // It is saved there. Now there is nothing to see.
        says(&mut m, &[]);
        m.delete();
        assert_eq!(m.controls(), [Control::Cancel, Control::EndSession]);
        m.press(Control::EndSession);
        assert!(matches!(sessions.try_recv(), Ok(sessions::Command::Tell { slot: 2, order: crate::session::Order::End })));
    }

    #[test]
    fn says_why_nothing_can_be_opened() {
        let (mut m, _commands, _sessions) = home(&["studio"]);
        for slot in 2..=11 {
            connected(&mut m, slot, &slot.to_string());
        }
        m.activate();
        assert!(m.refusal().unwrap().starts_with("All 10"));
        assert_eq!((m.controls(), m.focus), (vec![Control::Cancel], Some(Control::Cancel)));
        m.hear_sessions(sessions::Event::Gone(5), now());
        m.hear_sessions(sessions::Event::Report { slot: 5, report: desk::tests::report("5", Some(1), crate::session::State::Finished) }, now());
        assert_eq!(m.refusal(), None);
        assert!(m.controls().contains(&Control::Open));

        // The picker goes with its machine.
        m.hear(Event::Machines(vec![]), now());
        assert_eq!((m.sheet(), m.controls()), (None, vec![Control::Clock, Control::Settings, Control::Power, Control::Sessions]));
    }

    /// Somebody is signed in, and the guard can be told things.
    fn guarded(ids: &[&str]) -> (Model, std::sync::mpsc::Receiver<Command>, std::sync::mpsc::Receiver<sessions::Command>, std::sync::mpsc::Receiver<Ask>) {
        let (mut m, commands, sessions) = home(ids);
        let (handle, asked) = guard::test_handle();
        m.hear_guard(guard::Event::Here(handle), now());
        assert_eq!(asked.try_recv(), Ok(Ask::Owned(true)), "a guard that has just started knows nothing");
        (m, commands, sessions, asked)
    }

    fn lock(m: &mut Model, commands: &std::sync::mpsc::Receiver<Command>) {
        said(m, Say::Locked(true));
        assert!(matches!(commands.try_recv(), Ok(Command::Locked(true))));
        m.hear(Event::Heard, now());
        m.hear(Event::Unlocking { email: "sam@example.com".into() }, now());
        m.hear(Event::Step(Step::InsertKey), now());
    }

    fn unsaved(m: &mut Model, names: &[&str]) {
        let unsaved = names.iter().map(|name| (*name).to_owned()).collect();
        let report = Report { open: Open::Rebase, started: Some(1), state: crate::session::State::Connected, unsaved };
        m.hear_sessions(sessions::Event::Report { slot: 2, report }, now());
    }

    #[test]
    fn nothing_can_be_pressed_before_the_guard_has_spoken() {
        let (handle, commands) = test_handle();
        let mut m = Model::new(Zones::default(), Volume::default(), Appearance::default(), Families::default());
        m.hear(Event::Ready(handle), now());
        m.hear(Event::SignedIn { email: "sam@example.com".into() }, now());
        m.hear(Event::Machines(vec![desk::tests::machine("studio")]), now());
        assert_eq!((m.controls(), m.focus), (vec![], None));
        m.press_in(Press::Row("studio".into()));
        assert_eq!(m.desk.sheet, None);

        // The worker was there first, so it hears of the lock now.
        said(&mut m, Say::Locked(true));
        assert!(matches!(commands.try_recv(), Ok(Command::Locked(true))));
        assert!(m.locked_screen());

        // And the other way round.
        let (handle, commands) = test_handle();
        let mut m = Model::new(Zones::default(), Volume::default(), Appearance::default(), Families::default());
        said(&mut m, Say::Locked(true));
        m.hear(Event::Ready(handle), now());
        assert!(matches!(commands.try_recv(), Ok(Command::Locked(true))));
    }

    #[test]
    fn a_touch_unlocks() {
        let (mut m, commands, _sessions, asked) = guarded(&["studio"]);
        m.press_in(Press::Row("studio".into()));
        assert!(m.sheet().is_some());
        m.press(Control::Power);
        assert_eq!(m.lock.menu, None, "the picker comes first");
        lock(&mut m, &commands);
        assert_eq!((m.sheet(), &m.lock.menu, m.focus), (None, &None, None), "a key that types presses nothing");
        assert_eq!(m.controls(), [Control::Power, Control::Anew]);
        m.press_in(Press::Row("studio".into()));
        assert_eq!(m.desk.sheet, None);

        m.hear(Event::UnknownKey, now());
        assert!(m.lock.key.unknown_key);
        m.hear(Event::Unlocking { email: "sam@example.com".into() }, now());
        assert!(m.lock.key.unknown_key, "it is the same wait");
        m.hear(Event::Step(Step::Checking), now());
        m.hear(Event::Unlocked, now());
        assert_eq!(asked.try_recv(), Ok(Ask::Unlock));
        assert!(m.locked_screen(), "the guard decides");
        said(&mut m, Say::Locked(false));
        assert!(!m.locked_screen());
        assert!(matches!(commands.try_recv(), Ok(Command::Locked(false))));
        assert_eq!(m.focus, Some(Control::Machines));
    }

    /// The key was right, but nothing unlocked. Another touch has to be able to.
    #[test]
    fn a_touch_that_did_nothing_can_be_repeated() {
        let (mut m, commands, _sessions, _asked) = guarded(&[]);
        lock(&mut m, &commands);
        m.hear(Event::Unlocked, now());
        said(&mut m, Say::Failed { what: "unlock".into(), why: "no".into() });
        assert!(matches!(commands.try_recv(), Ok(Command::Locked(true))));
        assert!(matches!(&m.lock.menu, Some(Menu::Choose { problem: Some(_) })));

        m.hear_guard(guard::Event::Gone("it ended".into()), now());
        said(&mut m, Say::Locked(true));
        assert!(matches!(commands.try_recv(), Ok(Command::Locked(true))), "the guard was started again");
    }

    #[test]
    fn the_guard_hears_when_the_lock_screen_can_be_seen() {
        let (mut m, commands, _sessions, asked) = guarded(&[]);
        m.lock.frame();
        lock(&mut m, &commands);
        assert!(m.lock.is_uncovered());
        m.lock.frame();
        assert!(asked.try_recv().is_err());
        m.lock.frame();
        assert_eq!(asked.try_recv(), Ok(Ask::Covered));
        assert!(!m.lock.is_uncovered());
        m.lock.frame();
        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn signing_in_unlocks_too_and_there_is_a_way_back() {
        let (mut m, commands, _sessions, _asked) = guarded(&[]);
        lock(&mut m, &commands);
        m.press(Control::Anew);
        assert!(matches!(commands.try_recv(), Ok(Command::Anew(true))));
        m.hear(Event::Heard, now());
        m.hear(signing_in(), now());
        assert_eq!(m.controls(), [Control::Power, Control::Known, Control::ChangeEmail]);
        m.press(Control::Known);
        assert!(matches!(commands.try_recv(), Ok(Command::Anew(false))));
        assert!(m.locked_screen());
    }

    /// Somebody else can sign in, but not into what is open.
    #[test]
    fn what_is_open_stays_with_its_person() {
        let (mut m, commands, sessions, _asked) = guarded(&[]);
        connected(&mut m, 2, "studio");
        lock(&mut m, &commands);
        m.press(Control::Anew);
        m.hear(Event::Heard, now());
        m.hear(signing_in(), now());
        assert_eq!(m.controls(), [Control::Power, Control::Known]);
        m.hear_sessions(sessions::Event::Report { slot: 2, report: desk::tests::report("studio", Some(1), crate::session::State::Finished) }, now());
        m.hear_sessions(sessions::Event::Gone(2), now());
        assert!(m.controls().contains(&Control::ChangeEmail));
        assert!(sessions.try_recv().is_err());
    }

    #[test]
    fn the_power_menu_lies_over_everything() {
        let (mut m, _commands, _sessions, asked) = guarded(&["studio"]);
        m.press_in(Press::Row("studio".into()));
        said(&mut m, Say::PowerButton);
        assert_eq!(m.sheet(), None);
        assert_eq!((m.controls(), m.focus), (vec![Control::LockNow, Control::Sleep, Control::Restart, Control::PowerOff], Some(Control::LockNow)));
        m.step(Towards::Down);
        assert_eq!(m.focus, Some(Control::Sleep));
        m.step(Towards::Last);
        m.step(Towards::Down);
        assert_eq!(m.focus, Some(Control::LockNow));
        m.back();
        assert_eq!((&m.lock.menu, m.focus), (&None, Some(Control::Machines)));

        for (control, ask) in [(Control::LockNow, Ask::Lock), (Control::Sleep, Ask::Sleep), (Control::Restart, Ask::Restart), (Control::PowerOff, Ask::PowerOff)] {
            said(&mut m, Say::PowerButton);
            m.press(control);
            assert_eq!((&m.lock.menu, asked.try_recv()), (&None, Ok(ask)));
        }
        said(&mut m, Say::PowerButton);
        said(&mut m, Say::PowerButton);
        assert_eq!(m.lock.menu, None, "the second press puts it away");
    }

    #[test]
    fn with_nobody_signed_in_there_is_nothing_to_lock() {
        let (mut m, _commands) = model();
        m.hear(Event::AskEmail { current: String::new(), problem: None }, now());
        m.press(Control::Power);
        assert_eq!(m.controls(), [Control::Sleep, Control::Restart, Control::PowerOff]);
        m.back();
        assert_eq!(m.focus, Some(Control::Field));
    }

    #[test]
    fn asks_before_what_is_not_saved_is_lost() {
        let (mut m, commands, sessions, asked) = guarded(&[]);
        unsaved(&mut m, &["a.txt"]);
        m.press(Control::Power);
        m.press(Control::PowerOff);
        assert!(asked.try_recv().is_err());
        assert_eq!((m.controls(), m.focus), (vec![Control::Cancel, Control::Anyway, Control::ShowSession], Some(Control::Cancel)));
        m.press(Control::ShowSession);
        assert!(matches!(sessions.try_recv(), Ok(sessions::Command::Show(2))));
        assert_eq!(m.lock.menu, None);

        m.press(Control::Power);
        m.press(Control::Restart);
        m.press(Control::Anyway);
        assert_eq!(asked.try_recv(), Ok(Ask::Restart));

        // Locked, it can't be shown.
        lock(&mut m, &commands);
        m.press(Control::Power);
        m.press(Control::PowerOff);
        assert_eq!(m.controls(), [Control::Cancel, Control::Anyway]);
    }

    #[test]
    fn says_why_the_guard_cannot() {
        let (mut m, _commands, _sessions, asked) = guarded(&[]);
        said(&mut m, Say::Failed { what: "go to sleep".into(), why: "it is busy".into() });
        assert_eq!(m.lock.menu, Some(Menu::Choose { problem: Some("Sunday can't go to sleep: it is busy.".into()) }));
        m.hear_guard(guard::Event::Gone("it ended".into()), now());
        m.press(Control::Sleep);
        assert!(matches!(&m.lock.menu, Some(Menu::Choose { problem: Some(why) }) if why.contains("it ended")));
        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn the_clock_asks_for_the_time_zone() {
        let (mut m, _commands, _sessions) = home(&["studio"]);
        m.zones = Zones::new(vec![crate::zones::Zone { name: "Asia/Tokyo".into(), place: "Tokyo".into(), about: "Japan".into() }]);
        m.press(Control::Clock);
        assert_eq!((m.field(), m.focus), (Some("time-zone"), Some(Control::Field)));
        assert_eq!(m.controls(), [Control::Power, Control::Close, Control::Field]);
        m.typed("japan".into());
        m.step(Towards::Down);
        assert_eq!(m.zones.selected().as_deref(), Some("Asia/Tokyo"));
        m.back();
        assert_eq!((&m.zones.ask, m.focus), (&None, Some(Control::Machines)));

        // It goes away when the device locks, and can't be opened there.
        m.press(Control::Clock);
        said(&mut m, Say::PowerButton);
        m.back();
        assert_eq!(m.focus, Some(Control::Field));
        said(&mut m, Say::Locked(true));
        assert_eq!(m.zones.ask, None);
        assert!(!m.controls().contains(&Control::Clock));
    }

    #[test]
    fn settings_are_groups_of_rows() {
        use crate::settings::{Group::*, Page};
        let (mut m, _commands, _sessions) = home(&["studio"]);
        m.press(Control::Settings);
        assert_eq!((m.controls(), m.focus), (vec![Control::Clock, Control::Power, Control::Close, Control::Rows(Appearance), Control::Rows(Account), Control::Rows(Device)], Some(Control::Rows(Appearance))));
        assert_eq!(m.sheet(), None);

        // The arrow keys move between the rows of a group, and Space flips a switch.
        m.step(Towards::Down);
        m.activate();
        assert_eq!(m.appearance, crate::settings::Appearance { date: true, hours24: false });
        m.move_focus(false);
        m.move_focus(false);
        assert_eq!(m.focus, Some(Control::Rows(Device)));

        // Sound is a page of its own, and Esc comes back to its row.
        m.activate();
        assert_eq!((m.settings.as_ref().map(|o| o.page), m.focus), (Some(Page::Sound), Some(Control::Rows(Volume))));
        m.step(Towards::Left);
        m.step(Towards::Left);
        assert_eq!(m.volume.level(), Some(0.3));
        m.step(Towards::Last);
        assert_eq!(m.volume.level(), Some(1.0));
        m.move_focus(false);
        m.step(Towards::Down);
        m.activate();
        assert!(!m.families.plays(Family::Service));
        assert!(m.samples.is_empty());
        // Right is the Play button, which plays a family that is off too.
        m.step(Towards::Right);
        m.activate();
        assert_eq!((m.samples.as_slice(), m.families.plays(Family::Service)), ([Cue::NetworkThere].as_slice(), false));
        m.step(Towards::Left);
        m.activate();
        assert!(m.families.plays(Family::Service));
        m.back();
        let open = m.settings.as_ref().unwrap();
        assert_eq!((open.page, open.item(Device, m.there()), m.focus), (Page::Main, Item::Sound, Some(Control::Rows(Device))));
        // Appearance's two rows, Account's two, then Device's first: the fifth of fourteen.
        assert_eq!(m.settings_position(), 4.0 / 13.0);

        // Esc on the page closes Settings, and the keyboard is on the item that opened them.
        m.back();
        assert_eq!((m.settings.is_none(), m.focus), (true, Some(Control::Settings)));
    }

    #[test]
    fn what_opens_over_settings_comes_back_to_them() {
        use crate::settings::Group::*;
        let (mut m, _commands, _sessions) = home(&["studio"]);
        let _wifi = with_wifi(&mut m, now());
        wifi_state(&mut m, &[bramble(wifi::Link::Online)], now());
        m.press(Control::Settings);
        assert_eq!(m.focus, Some(Control::Rows(Network)));
        m.activate();
        assert!(m.wifi.screen().is_some());
        assert_eq!(m.shown_settings(), None);
        m.back();
        assert_eq!((m.wifi.screen(), m.focus), (None, Some(Control::Rows(Network))));

        m.press_row(Item::TimeZone);
        assert_eq!((m.field(), m.focus), (Some("time-zone"), Some(Control::Field)));
        m.back();
        assert_eq!(m.focus, Some(Control::Rows(Device)));
        assert!(m.shown_settings().is_some());

        // A locked device hides them, and they are there again for whoever unlocks it.
        said(&mut m, Say::Locked(true));
        assert_eq!((m.shown_settings(), m.controls().contains(&Control::Settings)), (None, false));
        said(&mut m, Say::Locked(false));
        assert!(m.shown_settings().is_some());
    }

    #[test]
    fn signing_out_asks_for_the_same_key() {
        let (mut m, commands, _sessions) = home(&["studio"]);
        let server = Server::parse("https://machines.example.com").unwrap();
        m.server = Some((server, Source::Image));
        while commands.try_recv().is_ok() {}
        m.press(Control::Settings);
        m.press_row(Item::Server);
        assert_eq!(m.settings.as_ref().unwrap().asking, None, "the image names it");
        m.press_row(Item::Account);
        assert_eq!((m.controls(), m.focus), (vec![Control::Cancel, Control::Confirm], Some(Control::Cancel)));
        m.back();
        assert_eq!((m.settings.as_ref().unwrap().asking, m.focus), (None, Some(Control::Rows(Group::Account))));
        m.activate();
        m.press(Control::Confirm);
        assert!(matches!(commands.try_recv(), Ok(Command::SignOut)));
        assert_eq!((&m.phase, m.settings.is_none(), m.email.as_deref()), (&Phase::Key(KeyPhase { email: "sam@example.com".into(), ..KeyPhase::default() }), true, None));
        assert!(m.controls().contains(&Control::ChangeEmail), "the way to somebody else");
    }

    #[test]
    fn changing_the_server_ends_the_worker() {
        let (mut m, commands, _sessions) = home(&["studio"]);
        m.server = Some((Server::parse("https://old.example.com:8443").unwrap(), Source::Device));
        while commands.try_recv().is_ok() {}
        m.press(Control::Settings);
        m.press_row(Item::Server);
        m.press(Control::Confirm);
        assert!(matches!(commands.try_recv(), Ok(Command::Stop)));
        assert_eq!(m.phase, Phase::Server { typed: "https://old.example.com:8443".into(), problem: None, checking: false });
        assert!(m.leave_server && m.worker.is_none() && m.settings.is_none());
        assert_eq!(m.focus, Some(Control::Field));
    }

    #[test]
    fn the_guard_keeps_how_soon_it_locks() {
        let (mut m, _commands, _sessions, asked) = guarded(&["studio"]);
        said(&mut m, Say::Locked(false));
        m.press(Control::Settings);
        m.press_row(Item::Lock);
        assert_eq!(m.settings.as_ref().unwrap().page, Page::Main, "the guard hasn't said yet");
        said(&mut m, Say::LocksAfter(15));
        said(&mut m, Say::SleepsAfter(Some(600)));
        m.press_row(Item::Lock);
        let open = m.settings.as_ref().unwrap();
        assert_eq!((open.page, open.item(Group::LockTimes, m.there()), m.focus), (Page::Lock, Item::LockAfter(15), Some(Control::Rows(Group::LockTimes))));
        while asked.try_recv().is_ok() {}
        m.step(Towards::Down);
        m.activate();
        assert_eq!(asked.try_recv(), Ok(Ask::LockAfter(30)));
        assert_eq!(m.lock.after, Some(15), "until the guard says so");
        said(&mut m, Say::LocksAfter(30));
        assert_eq!(m.lock.after, Some(30));
        m.press(Control::Rows(Group::SleepTimes));
        m.press_row(Item::SleepAfter(None));
        assert_eq!(asked.try_iter().last(), Some(Ask::SleepAfter(None)));
        assert_eq!(m.lock.sleeps, Some(Some(600)), "until the guard says so");
        said(&mut m, Say::SleepsAfter(None));
        assert_eq!(m.lock.sleeps, Some(None));
        m.back();
        let open = m.settings.as_ref().unwrap();
        assert_eq!((open.page, open.item(Group::Device, m.there())), (Page::Main, Item::Lock));
    }

    #[test]
    fn a_powerwash_is_asked_of_the_guard() {
        let (mut m, _commands, _sessions, asked) = guarded(&["studio"]);
        said(&mut m, Say::Locked(false));
        m.press(Control::Settings);
        m.press_row(Item::Powerwash);
        assert_eq!((m.controls(), m.focus), (vec![Control::Cancel, Control::Confirm], Some(Control::Cancel)));
        while asked.try_recv().is_ok() {}
        m.press(Control::Cancel);
        assert_eq!(asked.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty), "nothing without Confirm");
        m.press_row(Item::Powerwash);
        m.press(Control::Confirm);
        assert_eq!(asked.try_recv(), Ok(Ask::Powerwash));
        assert_eq!((m.settings.as_ref().unwrap().asking, m.focus), (None, Some(Control::Rows(Group::Device))));
        // It can't be done: the power menu says why, as for a restart.
        said(&mut m, Say::Failed { what: "request a powerwash".into(), why: "no EFI".into() });
        assert_eq!(m.lock.menu, Some(Menu::Choose { problem: Some("Sunday can't request a powerwash: no EFI.".into()) }));
    }

    #[test]
    fn sunday_is_installed_once_the_word_is_typed() {
        let (mut m, _commands, _sessions, asked) = guarded(&["studio"]);
        said(&mut m, Say::Locked(false));
        m.press(Control::Settings);
        while asked.try_recv().is_ok() {}
        // Without a disk, the row only says why.
        m.press_row(Item::Install);
        assert_eq!(m.settings.as_ref().unwrap().asking, None);
        m.install.target = Ok(install::Disk { name: "nvme0n1".into(), model: Some("Disk".into()), bytes: 1_000_204_886_016 });
        m.press_row(Item::Install);
        assert_eq!((m.controls(), m.focus, m.field()), (vec![Control::Field, Control::Cancel, Control::Confirm], Some(Control::Field), Some("install-word")));
        m.typed("instal".into());
        m.press(Control::Confirm);
        assert_eq!(asked.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty), "nothing without the word");
        assert_eq!(m.settings.as_ref().unwrap().asking, Some(Question::Install));
        m.press(Control::Cancel);
        m.press_row(Item::Install);
        assert_eq!(m.settings.as_ref().unwrap().typed, "", "the word is typed each time");
        m.typed("install".into());
        m.press(Control::Confirm);
        assert_eq!(asked.try_recv(), Ok(Ask::Install));
        assert_eq!((m.settings.as_ref().unwrap().asking, m.focus, &m.install.now), (None, Some(Control::Rows(Group::Device)), &Installing::Running));
        m.press_row(Item::Install);
        assert_eq!(m.settings.as_ref().unwrap().asking, None, "one at a time");
        said(&mut m, Say::InstallFailed("this computer has no internal disk".into()));
        assert_eq!(m.install.now, Installing::Failed("this computer has no internal disk".into()));
        m.press_row(Item::Install);
        m.typed("install".into());
        m.press(Control::Confirm);
        said(&mut m, Say::Installed);
        assert_eq!(m.install.now, Installing::Done);
        // Done, the row restarts.
        while asked.try_recv().is_ok() {}
        m.press_row(Item::Install);
        assert_eq!(asked.try_recv(), Ok(Ask::Restart));
        m.install.now = Installing::Running;
        m.hear_guard(guard::Event::Gone("it ended".into()), Now::read());
        assert!(matches!(&m.install.now, Installing::Failed(why) if why.starts_with("Sunday's guard ended before it was done: it ended")));
    }

    #[test]
    fn an_update_is_looked_for_and_then_started() {
        use crate::updates::tests::{running, waiting};
        let (mut m, _commands, _sessions, asked) = guarded(&["studio"]);
        said(&mut m, Say::Locked(false));
        m.press(Control::Settings);
        while asked.try_recv().is_ok() {}
        m.press_row(Item::Update);
        assert_eq!((asked.try_recv(), m.updates.now()), (Ok(Ask::Update), updates::Now::Running("")));
        m.press_row(Item::Update);
        assert!(asked.try_recv().is_err(), "it runs already");
        said(&mut m, Say::UpdateFailed("no unit".into()));
        assert_eq!(m.updates.now(), updates::Now::Failed("no unit"));
        m.press_row(Item::Update);
        assert_eq!(asked.try_recv(), Ok(Ask::Update), "it can be tried again");
        // As when the daily check began by itself.
        m.updates.hear(Ok(running("Updating to 'v2'.")));
        m.press_row(Item::Update);
        assert!(asked.try_recv().is_err());
        m.updates.hear(Ok(waiting("v2")));
        // What isn't saved is asked about first, as for any restart.
        unsaved(&mut m, &["notes.md"]);
        m.press_row(Item::Update);
        assert_eq!((asked.try_recv().is_err(), &m.lock.menu), (true, &Some(Menu::Sure(Way::Restart))));
        m.press(Control::Cancel);
        unsaved(&mut m, &[]);
        m.press_row(Item::Update);
        assert_eq!(asked.try_recv(), Ok(Ask::Restart));
    }

    #[test]
    fn reporting_begins_by_itself_and_settings_turn_it_off() {
        use crate::reporting::{self, tests::waiting};
        let (mut m, commands) = model();
        let (handle, asked) = reporting::test_handle();
        m.reporting.hear(reporting::Event::Ready(handle));
        let machines = || Event::Machines(vec![desk::tests::machine("studio")]);
        m.hear(Event::SignedIn { email: "sam@example.com".into() }, now());
        assert!(asked.try_recv().is_err(), "the server hasn't answered yet");
        m.hear(machines(), now());
        m.hear(machines(), now());
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [reporting::Command::Set(true)]);
        m.reporting.hear(reporting::Event::Seen { on: true, now: waiting() });
        m.tick(later(now(), 60));
        assert!(asked.try_recv().is_err(), "nobody looks at it");
        m.press(Control::Settings);
        m.tick(now());
        assert_eq!(asked.try_recv(), Ok(reporting::Command::Look));
        m.press_row(Item::Reporting);
        assert_eq!((asked.try_recv(), m.reporting.on), (Ok(reporting::Command::Set(false)), false));
        // Signed out, it goes on as it was, and is looked after at the next sign-in.
        m.press_row(Item::Reporting);
        while asked.try_recv().is_ok() {}
        m.press_row(Item::Account);
        m.press(Control::Confirm);
        assert!(asked.try_recv().is_err());
        while commands.try_recv().is_ok() {
            m.hear(Event::Heard, now());
        }
        m.hear(signing_in(), now());
        m.hear(Event::SignedIn { email: "sam@example.com".into() }, now());
        m.hear(machines(), now());
        assert_eq!(asked.try_recv(), Ok(reporting::Command::Set(true)));
    }

    #[test]
    fn a_report_is_saved_by_the_guard() {
        let (mut m, _commands, _sessions, asked) = guarded(&["studio"]);
        said(&mut m, Say::Locked(false));
        m.press(Control::Settings);
        while asked.try_recv().is_ok() {}
        m.press_row(Item::Report);
        m.press_row(Item::Report);
        assert_eq!(asked.try_recv(), Ok(Ask::SaveReport));
        assert_eq!(asked.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty), "one at a time");
        assert_eq!(m.report, settings::Report::Saving);
        said(&mut m, Say::ReportFailed("full".into()));
        assert_eq!(m.report, settings::Report::Failed("full".into()));
        m.press_row(Item::Report);
        said(&mut m, Say::ReportSaved);
        assert!(matches!(m.report, settings::Report::Saved(_)));
        m.press_row(Item::Report);
        m.hear_guard(guard::Event::Gone("it ended".into()), Now::read());
        assert_eq!(m.report, settings::Report::Failed("Sunday's guard ended before it was done: it ended".into()));
        m.press_row(Item::Report);
        assert_eq!(m.report, settings::Report::Failed("Sunday's guard isn't there: it ended".into()));
    }

    #[test]
    fn a_report_is_written_by_the_guard_and_sent_by_the_worker() {
        let (mut m, commands, _sessions, asked) = guarded(&["studio"]);
        said(&mut m, Say::Locked(false));
        m.press(Control::Settings);
        while asked.try_recv().is_ok() {}
        m.send_report();
        m.send_report();
        assert_eq!((asked.try_recv(), asked.try_recv().is_err()), (Ok(Ask::CollectReport), true), "one at a time");
        assert_eq!(m.report, settings::Report::Collecting);
        said(&mut m, Say::ReportCollected);
        assert!(matches!(commands.try_recv(), Ok(Command::SendReport)));
        assert_eq!(m.report, settings::Report::Sending);
        // The answer counts, also when it comes before the worker has said that it heard.
        m.hear(Event::ReportSent(Ok("report-1.txt.gz".into())), now());
        assert!(matches!(&m.report, settings::Report::Sent { name, .. } if name == "report-1.txt.gz"));
        m.send_report();
        assert_eq!(asked.try_recv(), Ok(Ask::CollectReport));
        said(&mut m, Say::ReportCollected);
        m.hear(Event::ReportSent(Err("the server answered 503".into())), now());
        assert_eq!(m.report, settings::Report::Failed("The report wasn't sent: the server answered 503.".into()));
        // One that nobody waits for isn't sent.
        while commands.try_recv().is_ok() {}
        said(&mut m, Say::ReportCollected);
        assert!(commands.try_recv().is_err());
        // The row's own button still saves.
        m.press_row(Item::Report);
        assert_eq!(asked.try_recv(), Ok(Ask::SaveReport));
    }

    #[test]
    fn settings_go_with_whoever_signed_in() {
        let (mut m, _commands, _sessions) = home(&["studio"]);
        m.press(Control::Settings);
        m.phase = Phase::Email { typed: String::new(), problem: None };
        m.settle();
        assert!(m.settings.is_none());
    }

    fn with_bluetooth(m: &mut Model) -> iced::futures::channel::mpsc::UnboundedReceiver<bluetooth::Command> {
        let (handle, commands) = bluetooth::test_handle();
        m.hear_bluetooth(bluetooth::Event::Ready(handle), now());
        commands
    }

    #[test]
    fn a_gamepad_is_added_while_the_device_stays_open() {
        use crate::pads::tests::{pad, state};
        use bluetooth::Command as Bt;
        let (mut m, _commands, _sessions, asked) = guarded(&["studio"]);
        let mut bt = with_bluetooth(&mut m);
        assert_eq!((bt.try_recv().unwrap(), bt.try_recv().unwrap()), (Bt::Power(false), Bt::Look(false)), "off until somebody turns it on");
        m.press(Control::Settings);
        m.press_row(Item::Bluetooth);
        assert_eq!(m.focus, Some(Control::Close), "there is no adapter yet");
        m.hear_bluetooth(state(false, &[], &[]), now());
        assert!(!m.controls().contains(&Control::Rows(Group::Pads)));
        m.press_row(Item::BluetoothOn);
        assert_eq!((bt.try_recv().unwrap(), m.pads.on), (Bt::Power(true), true));
        m.hear_bluetooth(state(true, &[], &[]), now());
        while asked.try_recv().is_ok() {}
        m.press_row(Item::AddPad);
        assert_eq!(bt.try_recv().unwrap(), Bt::Look(true));
        assert_eq!((asked.try_recv(), m.focus), (Ok(Ask::Pairing(true)), Some(Control::Close)));

        // The first that is found has the keyboard, and keeps it when another comes before it.
        let (one, two) = (pad("one"), pad("two"));
        m.hear_bluetooth(state(true, &[], std::slice::from_ref(&two)), now());
        assert_eq!(m.focus, Some(Control::Rows(Group::Found)));
        m.hear_bluetooth(state(true, &[], &[one.clone(), two.clone()]), now());
        m.activate();
        assert_eq!(bt.try_recv().unwrap(), Bt::Do(Act::Pair, two.id.clone()));
        m.press_row(Item::Found(0));
        assert!(bt.try_recv().is_err(), "one at a time");

        // Locked by hand, it goes on, but nothing more is looked for.
        said(&mut m, Say::Locked(true));
        assert_eq!((bt.try_recv().unwrap(), bt.try_recv().is_err()), (Bt::Look(false), true));
        assert_eq!(asked.try_recv(), Ok(Ask::Pairing(false)));
        said(&mut m, Say::Locked(false));
        assert_eq!((bt.try_recv().unwrap(), asked.try_recv()), (Bt::Look(true), Ok(Ask::Pairing(true))));

        // Paired, it is in the list, and the device locks as always.
        m.hear_bluetooth(state(true, std::slice::from_ref(&two), std::slice::from_ref(&one)), now());
        m.hear_bluetooth(bluetooth::Event::Done { act: Act::Pair, id: two.id.clone(), result: Ok(()) }, now());
        let open = m.settings.as_ref().unwrap();
        assert_eq!((open.page, open.item(Group::Pads, m.there())), (Page::Bluetooth, Item::Pad(0)));
        assert_eq!((bt.try_recv().unwrap(), asked.try_recv()), (Bt::Look(false), Ok(Ask::Pairing(false))));
    }

    #[test]
    fn leaving_stops_a_pairing() {
        use crate::pads::tests::{pad, state};
        use bluetooth::Command as Bt;
        let (mut m, _commands, _sessions) = home(&["studio"]);
        m.pads = Pads::new(true);
        let mut bt = with_bluetooth(&mut m);
        let one = pad("one");
        m.hear_bluetooth(state(true, &[], &[]), now());
        m.press(Control::Settings);
        m.press_row(Item::Bluetooth);
        m.press_row(Item::AddPad);
        m.hear_bluetooth(state(true, &[], std::slice::from_ref(&one)), now());
        m.activate();
        while bt.try_recv().is_ok() {}
        m.back();
        assert_eq!((bt.try_recv().unwrap(), bt.try_recv().unwrap()), (Bt::Look(false), Bt::Cancel(one.id.clone())));
        let open = m.settings.as_ref().unwrap();
        assert_eq!((open.page, open.item(Group::Pads, m.there()), m.focus), (Page::Bluetooth, Item::AddPad, Some(Control::Rows(Group::Pads))));
        m.hear_bluetooth(bluetooth::Event::Done { act: Act::Pair, id: one.id, result: Err(bluetooth::Trouble::NoAnswer) }, now());
        assert_eq!(m.pads.problem(), None, "nobody waits for it");
    }

    #[test]
    fn a_paired_gamepad_connects_and_is_forgotten() {
        use crate::pads::tests::{pad, state};
        use bluetooth::{Command as Bt, Event::Done, Trouble};
        let (mut m, _commands, _sessions) = home(&["studio"]);
        m.pads = Pads::new(true);
        let mut bt = with_bluetooth(&mut m);
        while bt.try_recv().is_ok() {}
        let one = pad("one");
        m.hear_bluetooth(state(true, std::slice::from_ref(&one), &[]), now());
        m.press(Control::Settings);
        m.press_row(Item::Bluetooth);
        m.press_row(Item::Pad(0));
        assert_eq!(bt.try_recv().unwrap(), Bt::Do(Act::Connect, one.id.clone()));
        m.hear_bluetooth(Done { act: Act::Connect, id: one.id.clone(), result: Err(Trouble::NoAnswer) }, now());
        assert!(m.pads.problem().is_some_and(|why| why.starts_with("one didn't answer.")));
        let on = bluetooth::Pad { connected: true, ..one.clone() };
        m.hear_bluetooth(state(true, &[on], &[]), now());
        m.activate();
        assert_eq!((bt.try_recv().unwrap(), m.pads.problem()), (Bt::Do(Act::Disconnect, one.id.clone()), None));
        m.hear_bluetooth(Done { act: Act::Disconnect, id: one.id.clone(), result: Ok(()) }, now());
        m.step(Towards::Right);
        m.activate();
        assert_eq!(bt.try_recv().unwrap(), Bt::Do(Act::Forget, one.id.clone()));
        m.hear_bluetooth(state(true, &[], &[]), now());
        m.hear_bluetooth(Done { act: Act::Forget, id: one.id, result: Ok(()) }, now());
        let open = m.settings.as_ref().unwrap();
        assert_eq!((open.item(Group::Pads, m.there()), open.beside, m.focus), (Item::AddPad, false, Some(Control::Rows(Group::Pads))));
    }
}
