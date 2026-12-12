//! What the Wi-Fi screens show, worked out from iwd's state and the person's presses.
//! Part of the model: nothing here draws, waits or looks at the clock by itself.

use std::time::{Duration, Instant};

use crate::wifi::{Command, Event, Handle, JoinError, Link, Network, Password, Security, State, Target};

/// The longest name a network can have (IEEE 802.11), in bytes.
const LONGEST_NAME: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    /// Choose a network.
    List,
    /// The name of a network that doesn't broadcast it.
    Name { typed: String, problem: Option<String> },
    Password(Entry),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub target: Target,
    pub name: String,
    pub typed: Password,
    pub shown: bool,
    pub problem: Option<String>,
}

/// A row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Listed(String),
    /// "Other network…"
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    First,
    Last,
}

#[derive(Debug)]
struct Join {
    number: u32,
    target: Target,
    name: String,
    with_password: bool,
}

#[derive(Debug, Default)]
pub struct Wifi {
    /// `None` until the thread has said something.
    state: Option<State>,
    /// A network cable does as well as Wi-Fi.
    cable: bool,
    screen: Option<Screen>,
    /// The screen opened by itself, because there is nothing else to do first.
    uninvited: bool,
    /// The row the arrow keys are on.
    selected: Option<Row>,
    /// The person put it there.
    moved: bool,
    joining: Option<Join>,
    /// The last network that couldn't be joined, and why.
    failure: Option<(Target, String)>,
    /// A password typed on this visit, in case the person comes back to it.
    kept: Option<(Target, Password)>,
    offline_since: Option<Instant>,
    /// It has been offline long enough to say so.
    offline_long: bool,
    was_online: bool,
    handle: Option<Handle>,
    number: u32,
}

impl Wifi {
    pub fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    pub fn selected(&self) -> Option<&Row> {
        self.selected.as_ref()
    }

    pub fn known(&self) -> bool {
        self.state.is_some()
    }

    pub fn cable(&self) -> bool {
        self.cable
    }

    pub fn networks(&self) -> &[Network] {
        match &self.state {
            Some(State::On(station)) => &station.networks,
            _ => &[],
        }
    }

    /// Why there is no Wi-Fi to speak of.
    pub fn unavailable(&self) -> Option<&str> {
        match &self.state {
            Some(State::Unavailable(why)) => Some(why),
            _ => None,
        }
    }

    /// The network Sunday is on.
    pub fn network(&self) -> Option<&Network> {
        self.networks().iter().find(|n| n.link == Link::Online)
    }

    pub fn online(&self) -> bool {
        self.cable || matches!(&self.state, Some(State::On(station)) if station.link == Link::Online)
    }

    /// There has been no network for a while.
    pub fn no_network(&self) -> bool {
        self.offline_long
    }

    /// The person can leave the screen: what is behind it can do something.
    pub fn can_close(&self) -> bool {
        !self.uninvited || self.online()
    }

    pub fn joining(&self) -> bool {
        self.joining.is_some()
    }

    pub fn joining_target(&self) -> Option<&Target> {
        self.joining.as_ref().map(|j| &j.target)
    }

    /// Why this network couldn't be joined, if it was the last one tried.
    pub fn failure(&self, network: &Network) -> Option<&str> {
        match &self.failure {
            Some((Target::Listed(id), why)) if *id == network.id => Some(why),
            _ => None,
        }
    }

    /// The rows that can be chosen, top to bottom.
    pub fn rows(&self) -> Vec<Row> {
        if self.unavailable().is_some() {
            return Vec::new();
        }
        let listed = self.networks().iter().filter(|n| can_join(n)).map(|n| Row::Listed(n.id.clone()));
        listed.chain([Row::Other]).collect()
    }

    /// Where the selected row is, from 0 at the top to 1 at the bottom of everything
    /// listed. Scrolled that far, a list of equal rows always has the row in view.
    pub fn position(&self) -> f32 {
        let networks = self.networks();
        match &self.selected {
            Some(Row::Listed(id)) => {
                let at = networks.iter().position(|n| n.id == *id).unwrap_or(0);
                at as f32 / networks.len() as f32
            }
            Some(Row::Other) => 1.0,
            None => 0.0,
        }
    }

    /// Whether this brought the network back.
    pub fn hear(&mut self, event: Event, now: Instant) -> bool {
        match event {
            Event::Ready(handle) => {
                self.handle = Some(handle);
                false
            }
            Event::State(state) => {
                let before = self.online();
                self.state = Some(state);
                self.settle(before, now)
            }
            Event::Answer { number, result } => {
                if self.joining.as_ref().is_some_and(|j| j.number == number) {
                    let join = self.joining.take().expect("just looked");
                    self.joined(join, result);
                }
                false
            }
        }
    }

    /// Whether this brought the network back.
    pub fn set_cable(&mut self, connected: bool, now: Instant) -> bool {
        let before = self.online();
        self.cable = connected;
        self.settle(before, now)
    }

    fn settle(&mut self, before: bool, now: Instant) -> bool {
        let online = self.online();
        if online {
            self.offline_since = None;
            self.offline_long = false;
            self.was_online = true;
            // It connected by itself while nobody had chosen anything.
            if self.uninvited && self.screen == Some(Screen::List) && self.joining.is_none() {
                self.close();
            }
        } else if self.state.is_some() && self.offline_since.is_none() {
            self.offline_since = Some(now);
        }
        // Rows come and go. The selection moves only when its own row has gone, or when
        // the first networks come to an empty list.
        let rows = self.rows();
        match &self.selected {
            Some(Row::Other) if !self.moved => self.select_first(),
            Some(row) if rows.contains(row) => {}
            _ => self.select_first(),
        }
        online && !before
    }

    fn select_first(&mut self) {
        self.selected = self.rows().first().cloned();
        self.moved = false;
    }

    fn select(&mut self, row: Row) {
        self.selected = Some(row);
        self.moved = true;
    }

    /// `patience`: how long to be offline before saying so. `first`: nothing can happen
    /// without a network, so choosing one may come first.
    pub fn tick(&mut self, now: Instant, patience: Duration, first: bool) {
        self.offline_long = self.offline_since.is_some_and(|since| now.duration_since(since) >= patience);
        let Some(State::On(station)) = &self.state else { return };
        // iwd takes a moment to join a network it knows.
        let hopeless = station.link == Link::Offline && !station.networks.is_empty() && !station.networks.iter().any(|n| n.known);
        if first && !self.was_online && self.screen.is_none() && !self.online() && (hopeless || self.offline_long) {
            self.open();
            self.uninvited = true;
        }
    }

    fn send(&self, command: Command) {
        self.handle.as_ref().expect("the thread is ready before it says anything").send(command);
    }

    fn show(&mut self, screen: Option<Screen>) {
        let looking = |screen: &Option<Screen>| *screen == Some(Screen::List);
        if looking(&self.screen) != looking(&screen) {
            self.send(Command::Look(looking(&screen)));
        }
        self.screen = screen;
    }

    pub fn open(&mut self) {
        self.uninvited = false;
        self.show(Some(Screen::List));
    }

    fn close(&mut self) {
        self.uninvited = false;
        self.failure = None;
        self.kept = None;
        self.select_first();
        self.show(None);
    }

    /// Esc, Cancel or Close: one screen back.
    pub fn back(&mut self) {
        if self.joining.take().is_some() {
            self.send(Command::Cancel);
        }
        match self.screen.take() {
            None => {}
            Some(Screen::List) => {
                self.screen = Some(Screen::List);
                if self.can_close() {
                    self.close();
                }
            }
            Some(Screen::Name { .. }) => {
                self.select(Row::Other);
                self.show(Some(Screen::List));
            }
            Some(Screen::Password(entry)) => {
                self.select(match &entry.target {
                    Target::Listed(id) => Row::Listed(id.clone()),
                    Target::Hidden(_) => Row::Other,
                });
                self.kept = Some((entry.target, entry.typed));
                self.show(Some(Screen::List));
            }
        }
    }

    pub fn step(&mut self, step: Step) {
        let rows = self.rows();
        let Some(last) = rows.len().checked_sub(1) else { return };
        let at = self.selected.as_ref().and_then(|s| rows.iter().position(|r| r == s)).unwrap_or(0);
        let to = match step {
            Step::Up => at.saturating_sub(1),
            Step::Down => (at + 1).min(last),
            Step::First => 0,
            Step::Last => last,
        };
        self.select(rows[to].clone());
    }

    /// Enter on a row, or a click.
    pub fn choose(&mut self, row: Row) {
        if !self.rows().contains(&row) {
            return;
        }
        self.select(row.clone());
        let Row::Listed(id) = row else {
            return self.show(Some(Screen::Name { typed: String::new(), problem: None }));
        };
        let network = self.networks().iter().find(|n| n.id == id).expect("it has a row").clone();
        if network.link != Link::Offline {
            return;
        }
        let refused = self.failure(&network).is_some();
        let target = Target::Listed(id);
        if network.security == Security::Open || (network.known && !refused) {
            self.join(target, network.name, None);
        } else {
            self.ask_password(target, network.name);
        }
    }

    fn ask_password(&mut self, target: Target, name: String) {
        let typed = match self.kept.take() {
            Some((kept, typed)) if kept == target => typed,
            _ => Password(String::new()),
        };
        self.show(Some(Screen::Password(Entry { target, name, typed, shown: false, problem: None })));
    }

    fn join(&mut self, target: Target, name: String, password: Option<Password>) {
        self.number += 1;
        self.failure = None;
        self.joining = Some(Join { number: self.number, target: target.clone(), name, with_password: password.is_some() });
        self.send(Command::Join { number: self.number, target, password });
    }

    /// The text of the field changed.
    pub fn typed(&mut self, text: String) {
        match &mut self.screen {
            Some(Screen::Name { typed, problem }) => {
                *typed = text;
                *problem = None;
            }
            Some(Screen::Password(entry)) => {
                entry.typed = Password(text);
                entry.problem = None;
            }
            Some(Screen::List) | None => {}
        }
    }

    pub fn show_password(&mut self) {
        if let Some(Screen::Password(entry)) = &mut self.screen {
            entry.shown = !entry.shown;
        }
    }

    /// Enter in the field, or the panel's button.
    pub fn submit(&mut self) {
        match &mut self.screen {
            Some(Screen::Name { typed, problem }) => {
                if typed.is_empty() {
                    *problem = Some("Enter the network's name.".to_owned());
                    return;
                }
                if typed.len() > LONGEST_NAME {
                    *problem = Some(format!("A network's name has at most {LONGEST_NAME} characters."));
                    return;
                }
                let name = typed.clone();
                // Not hidden after all.
                if let Some(network) = self.networks().iter().find(|n| n.name == name && can_join(n)) {
                    let row = Row::Listed(network.id.clone());
                    self.show(Some(Screen::List));
                    return self.choose(row);
                }
                self.join(Target::Hidden(name.clone()), name, None);
            }
            Some(Screen::Password(entry)) => {
                if entry.typed.0.is_empty() {
                    entry.problem = Some("Enter the password.".to_owned());
                    return;
                }
                entry.problem = None;
                let (target, name, typed) = (entry.target.clone(), entry.name.clone(), entry.typed.clone());
                self.join(target, name, Some(typed));
            }
            Some(Screen::List) | None => {}
        }
    }

    fn joined(&mut self, join: Join, result: Result<(), JoinError>) {
        let Join { target, name, with_password, .. } = join;
        let error = match result {
            Ok(()) => return self.close(),
            Err(JoinError::NeedsPassword) => return self.ask_password(target, name),
            Err(error) => error,
        };
        // For the panel, and for the row in the list.
        let (sentence, short) = match error {
            JoinError::NeedsPassword => unreachable!("handled above"),
            JoinError::Malformed => (
                "A Wi-Fi password has 8 to 63 characters, without accents or emoji.".to_owned(),
                "Couldn't join: check the password".to_owned(),
            ),
            JoinError::NotFound => (
                format!("No network called {name} answered. Check the name, or move closer to it."),
                "Couldn't join: it didn't answer".to_owned(),
            ),
            JoinError::AlreadyKnown => (
                format!("Sunday knows {name} already, and joins it when it's in range."),
                "Couldn't join: it isn't in range".to_owned(),
            ),
            JoinError::Failed if with_password => (
                format!("Couldn't join {name}. Check the password and try again."),
                "Couldn't join: check the password".to_owned(),
            ),
            JoinError::Failed => (
                format!("Couldn't join {name}. Try again, or move closer to it."),
                "Couldn't join. Try again, or move closer to it".to_owned(),
            ),
            JoinError::Other(reason) => (format!("Couldn't join {name}: {reason}"), format!("Couldn't join: {reason}")),
        };
        match &mut self.screen {
            Some(Screen::Password(entry)) if entry.target == target => entry.problem = Some(sentence),
            Some(Screen::Name { problem, .. }) => *problem = Some(sentence),
            _ => {}
        }
        self.failure = Some((target, short));
    }
}

/// Sunday has no way yet to sign in to a network with an account, and iwd refuses WEP.
pub fn can_join(network: &Network) -> bool {
    matches!(network.security, Security::Open | Security::Password)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::wifi::{Signal, Station, test_handle};
    use iced::futures::channel::mpsc::UnboundedReceiver;

    const PATIENCE: Duration = Duration::from_secs(15);

    pub fn network(name: &str, security: Security) -> Network {
        Network { id: format!("/{name}"), name: name.into(), security, known: false, signal: Signal::Good, link: Link::Offline }
    }

    pub fn state(networks: &[Network]) -> Event {
        let links = [Link::Online, Link::Connecting];
        let link = links.into_iter().find(|l| networks.iter().any(|n| n.link == *l)).unwrap_or(Link::Offline);
        Event::State(State::On(Station { link, networks: networks.to_vec() }))
    }

    fn online(mut network: Network) -> Network {
        (network.link, network.known) = (Link::Online, true);
        network
    }

    fn wifi(networks: &[Network]) -> (Wifi, UnboundedReceiver<Command>, Instant) {
        let (handle, commands) = test_handle();
        let now = Instant::now();
        let mut w = Wifi::default();
        w.hear(Event::Ready(handle), now);
        w.hear(state(networks), now);
        (w, commands, now)
    }

    fn bramble() -> Network {
        network("Bramble", Security::Password)
    }

    fn row(name: &str) -> Row {
        Row::Listed(format!("/{name}"))
    }

    fn entry(w: &Wifi) -> &Entry {
        match w.screen() {
            Some(Screen::Password(entry)) => entry,
            other => panic!("expected the password screen, found {other:?}"),
        }
    }

    /// The last join that was sent, past everything else.
    fn sent(commands: &mut UnboundedReceiver<Command>) -> Option<(u32, Target, Option<Password>)> {
        let mut last = None;
        while let Ok(command) = commands.try_recv() {
            if let Command::Join { number, target, password } = command {
                last = Some((number, target, password));
            }
        }
        last
    }

    #[test]
    fn opens_by_itself_when_no_network_is_known() {
        let (mut w, _c, now) = wifi(&[bramble()]);
        w.tick(now, PATIENCE, true);
        assert_eq!(w.screen(), Some(&Screen::List));
        assert!(!w.can_close(), "there is nothing to go back to");
        w.back();
        assert_eq!(w.screen(), Some(&Screen::List));
    }

    #[test]
    fn waits_for_a_known_network_first() {
        let known = Network { known: true, ..bramble() };
        let (mut w, _c, now) = wifi(std::slice::from_ref(&known));
        w.tick(now + Duration::from_secs(14), PATIENCE, true);
        assert_eq!(w.screen(), None);
        assert!(!w.no_network());
        w.tick(now + PATIENCE, PATIENCE, true);
        assert_eq!(w.screen(), Some(&Screen::List));
        assert!(w.no_network());
        // It made it after all.
        assert!(w.hear(state(&[online(known)]), now), "the network is back");
        assert_eq!(w.screen(), None);
        assert!(!w.no_network());
    }

    #[test]
    fn stays_away_once_signed_in_or_after_being_online() {
        let (mut w, _c, now) = wifi(&[bramble()]);
        w.tick(now + PATIENCE, PATIENCE, false);
        assert_eq!(w.screen(), None);

        let (mut w, _c, now) = wifi(&[online(bramble())]);
        w.hear(state(&[bramble()]), now);
        w.tick(now + PATIENCE, PATIENCE, true);
        assert_eq!(w.screen(), None);
        assert!(w.no_network(), "a banner says so instead");
    }

    #[test]
    fn a_cable_is_a_network_too() {
        let (mut w, _c, now) = wifi(&[bramble()]);
        w.tick(now, PATIENCE, true);
        assert!(w.set_cable(true, now));
        assert_eq!(w.screen(), None);
        w.tick(now + PATIENCE, PATIENCE, true);
        assert_eq!(w.screen(), None);
        assert!(!w.no_network());
    }

    #[test]
    fn joins_with_a_password() {
        let (mut w, mut commands, now) = wifi(&[bramble()]);
        w.open();
        w.choose(row("Bramble"));
        assert_eq!(entry(&w).name, "Bramble");
        w.submit();
        assert_eq!(entry(&w).problem.as_deref(), Some("Enter the password."));
        assert_eq!(sent(&mut commands), None);

        w.typed("wrong horse".into());
        assert_eq!(entry(&w).problem, None);
        w.submit();
        assert!(w.joining());
        let (number, target, password) = sent(&mut commands).unwrap();
        assert_eq!((target, password), (Target::Listed("/Bramble".into()), Some(Password("wrong horse".into()))));
        w.hear(Event::Answer { number, result: Err(JoinError::Failed) }, now);
        assert_eq!(entry(&w).problem.as_deref(), Some("Couldn't join Bramble. Check the password and try again."));
        assert_eq!(w.failure(&bramble()), Some("Couldn't join: check the password"));

        w.typed("correct horse".into());
        w.submit();
        let (number, ..) = sent(&mut commands).unwrap();
        w.hear(Event::Answer { number, result: Ok(()) }, now);
        assert_eq!(w.screen(), None);
        assert_eq!(w.failure(&bramble()), None);
    }

    #[test]
    fn keeps_the_password_until_the_screen_closes() {
        let (mut w, _c, _) = wifi(&[bramble(), network("Larkspur", Security::Password)]);
        w.open();
        w.choose(row("Larkspur"));
        w.typed("half a pass".into());
        w.back();
        assert_eq!((w.screen(), w.selected()), (Some(&Screen::List), Some(&row("Larkspur"))));
        w.choose(row("Larkspur"));
        assert_eq!(entry(&w).typed.0, "half a pass");
        w.back();
        w.back();
        assert_eq!(w.screen(), None);
        w.open();
        w.choose(row("Larkspur"));
        assert_eq!(entry(&w).typed.0, "");
    }

    #[test]
    fn a_known_network_is_asked_for_only_after_it_failed() {
        let known = Network { known: true, ..bramble() };
        let (mut w, mut commands, now) = wifi(&[known]);
        w.open();
        w.choose(row("Bramble"));
        let (number, _, password) = sent(&mut commands).unwrap();
        assert_eq!(password, None);
        assert_eq!(w.screen(), Some(&Screen::List));
        w.hear(Event::Answer { number, result: Err(JoinError::Failed) }, now);
        w.choose(row("Bramble"));
        assert_eq!(entry(&w).name, "Bramble");
    }

    #[test]
    fn joins_a_hidden_network() {
        let (mut w, mut commands, now) = wifi(&[bramble()]);
        w.open();
        w.choose(Row::Other);
        w.submit();
        assert!(matches!(w.screen(), Some(Screen::Name { problem: Some(_), .. })));
        w.typed("Attic".into());
        w.submit();
        let (number, target, _) = sent(&mut commands).unwrap();
        assert_eq!(target, Target::Hidden("Attic".into()));
        w.hear(Event::Answer { number, result: Err(JoinError::NeedsPassword) }, now);
        assert_eq!(entry(&w).name, "Attic");
        w.back();
        assert_eq!(w.selected(), Some(&Row::Other));

        // The name of one that is in the list leads to its row.
        w.choose(Row::Other);
        w.typed("Bramble".into());
        w.submit();
        assert_eq!(entry(&w).target, Target::Listed("/Bramble".into()));
    }

    #[test]
    fn an_answer_to_a_stopped_join_is_ignored() {
        let (mut w, mut commands, now) = wifi(&[bramble()]);
        w.open();
        w.choose(row("Bramble"));
        w.typed("correct horse".into());
        w.submit();
        let (number, ..) = sent(&mut commands).unwrap();
        w.back();
        assert!(matches!(commands.try_recv(), Ok(Command::Cancel)));
        assert!(!w.joining());
        w.hear(Event::Answer { number, result: Err(JoinError::Other("Operation aborted".into())) }, now);
        assert_eq!(w.failure(&bramble()), None);
    }

    #[test]
    fn the_first_network_is_selected_unless_the_person_moved() {
        let (mut w, _c, now) = wifi(&[]);
        w.open();
        assert_eq!(w.selected(), Some(&Row::Other));
        w.hear(state(&[bramble()]), now);
        assert_eq!(w.selected(), Some(&row("Bramble")));
        w.step(Step::Down);
        w.hear(state(&[network("Attic", Security::Open), bramble()]), now);
        assert_eq!(w.selected(), Some(&Row::Other));
    }

    #[test]
    fn arrows_skip_what_cannot_be_joined() {
        let networks = [bramble(), network("Campus", Security::Enterprise), network("Fernway", Security::Open)];
        let (mut w, _c, now) = wifi(&networks);
        w.open();
        assert_eq!(w.selected(), Some(&row("Bramble")));
        w.step(Step::Down);
        assert_eq!(w.selected(), Some(&row("Fernway")));
        w.step(Step::Down);
        w.step(Step::Down);
        assert_eq!((w.selected(), w.position()), (Some(&Row::Other), 1.0));
        w.step(Step::First);
        assert_eq!((w.selected(), w.position()), (Some(&row("Bramble")), 0.0));
        w.choose(row("Campus"));
        assert_eq!(w.screen(), Some(&Screen::List));

        // The selection stays on its row when others come, and moves when it goes.
        w.step(Step::Down);
        w.hear(state(&[network("Attic", Security::Open), bramble(), network("Fernway", Security::Open)]), now);
        assert_eq!(w.selected(), Some(&row("Fernway")));
        w.hear(state(&[bramble()]), now);
        assert_eq!(w.selected(), Some(&row("Bramble")));
    }
}
