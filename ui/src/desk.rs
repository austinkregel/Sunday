//! What Home knows of its sessions, and of where the keyboard is among them and the
//! machines: the strip of tiles (SessionSwitcher), what a machine's row says of them
//! (MachineRow), and the two things that open over Home, to start a session (SessionPicker)
//! and to end one (Dialog). model.rs decides when each is there.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::server::Machine;
use crate::session::{Kind, Login, Open, Order, SLOTS, State, Stream};
use crate::sessions::{Command, Event, Handle};

/// Tiles side by side in the strip.
pub const COLUMNS: usize = 4;
/// Letters typed this soon after each other are the start of one name.
const SAME_WORD: Duration = Duration::from_secs(1);
const STOPPED: &str = "it stopped unexpectedly";
pub const ALL_IN_USE: &str = "All 10 session slots are in use. End a session on Home to open another.";

/// A session, on the console it has from its start until it is closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub open: Open,
    /// In Unix milliseconds.
    pub started: Option<i64>,
    pub state: State,
    /// The files with changes that ending it would lose.
    pub unsaved: Vec<String>,
    /// Why it ended, while it is being opened again.
    ended: Option<String>,
    /// The program of the ended session has the console still, and is on its way out.
    next: bool,
}

impl Tile {
    /// One that has never had anything to show has no tile of its own.
    pub fn has_begun(&self) -> bool {
        self.started.is_some() || self.ended.is_some()
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.state, State::Ended { .. })
    }
}

/// Where the arrow keys stop in the strip. An ended session has nothing to show, but two
/// buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Home,
    /// Rebase, while it doesn't run.
    Rebase,
    Session(u8),
    Reconnect(u8),
    Close(u8),
}

impl Stop {
    fn slot(self) -> Option<u8> {
        match self {
            Stop::Home | Stop::Rebase => None,
            Stop::Session(slot) | Stop::Reconnect(slot) | Stop::Close(slot) => Some(slot),
        }
    }
}

/// What lies over Home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sheet {
    /// The session to open on this machine: a terminal, with the account to open it as, or a
    /// game.
    Open { machine: String, kind: Kind, account: String, problem: Option<String>, game: Game },
    /// Whether to end this one.
    End(u8),
}

/// How far the picker is with a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Game {
    /// Nothing is asked: the picker is on terminals.
    None,
    /// Asking what the machine offers. `pin` is for pairing, if it comes to that.
    Looking { job: u64, pin: String },
    /// The PIN is to be typed into Sunshine.
    Pairing { job: u64, pin: String },
    /// What it offers, and the one the keyboard is on.
    Apps { keys: PathBuf, apps: Vec<String>, at: usize },
    /// `was_paired`: Sunshine may have forgotten this device, and pairing again would help.
    Failed { why: String, was_paired: bool },
}

impl Game {
    /// The work that Home waits for.
    pub fn job(&self) -> Option<u64> {
        match self {
            Game::Looking { job, .. } | Game::Pairing { job, .. } => Some(*job),
            Game::None | Game::Apps { .. } | Game::Failed { .. } => None,
        }
    }
}

/// The buttons in a machine's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowButton {
    /// Asks for the account to use, before a terminal is opened.
    Account,
    /// Opens the terminal, shows it, or stops it from being opened.
    Terminal,
    /// The same for a game, which is chosen first.
    Game,
}

/// What a machine's row can do about its terminal, or its game.
#[derive(Debug, PartialEq, Eq)]
pub enum OnMachine<'a> {
    /// None is open on it.
    None,
    Opening(u8),
    Running(u8),
    /// The last one couldn't be opened.
    Failed(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Towards {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

#[derive(Default)]
pub struct Desk {
    handle: Option<Handle>,
    tiles: BTreeMap<u8, Tile>,
    /// The consoles with a session's program on them.
    taken: BTreeSet<u8>,
    /// Why the last session of a kind on a machine couldn't be opened, and under `None`,
    /// Rebase.
    failures: HashMap<Option<(String, Kind)>, String>,
    /// The account last used on each machine.
    pub accounts: BTreeMap<String, String>,
    pub sheet: Option<Sheet>,
    stop: Option<Stop>,
    row: Option<String>,
    /// The keyboard is on this button of the row.
    in_row: Option<RowButton>,
    typed: Option<(String, Instant)>,
}

impl Desk {
    fn send(&self, command: Command) {
        self.handle.as_ref().expect("nothing is offered before the thread is ready").send(command);
    }

    fn tell(&self, slot: u8, order: Order) {
        self.send(Command::Tell { slot, order });
    }

    /// Whether sessions can be opened yet.
    pub fn ready(&self) -> bool {
        self.handle.is_some()
    }

    pub fn hear(&mut self, event: Event) {
        match event {
            Event::Ready { handle, running } => {
                self.handle = Some(handle);
                self.taken = running.into_iter().collect();
            }
            Event::Report { slot, report } => {
                let place = report.open.place();
                let before = self.tiles.remove(&slot);
                // What it says on its way out is no news.
                if before.as_ref().is_some_and(|tile| tile.next) {
                    self.tiles.extend(before.map(|tile| (slot, tile)));
                    return;
                }
                let ended = before.and_then(|tile| tile.ended).filter(|_| report.started.is_none());
                let state = match (report.state, &ended) {
                    (State::Finished, None) => return,
                    (State::Finished, Some(why)) => State::Ended { why: why.clone() },
                    (State::Failed { why }, None) => {
                        self.failures.insert(place, why);
                        return;
                    }
                    (State::Failed { why }, Some(_)) => State::Ended { why },
                    (state, _) => state,
                };
                self.failures.remove(&place);
                self.tiles.insert(slot, Tile { open: report.open, started: report.started, state, unsaved: report.unsaved, ended, next: false });
            }
            Event::Gone(slot) => {
                self.taken.remove(&slot);
                let Some(mut tile) = self.tiles.remove(&slot) else { return };
                if std::mem::take(&mut tile.next) && !tile.has_ended() {
                    self.begin(slot, tile);
                } else if tile.has_ended() {
                    self.tiles.insert(slot, tile);
                } else if tile.has_begun() {
                    self.tiles.insert(slot, Tile { state: State::Ended { why: STOPPED.to_owned() }, unsaved: Vec::new(), ended: None, ..tile });
                } else {
                    self.failures.insert(tile.open.place(), STOPPED.to_owned());
                }
            }
            Event::NotShown { slot, why } => {
                if let Some(tile) = self.tiles.get(&slot) {
                    self.failures.insert(tile.open.place(), format!("Sunday can't show it: {why}"));
                }
            }
        }
        // It was about a session that is no longer there to end.
        if let Some(Sheet::End(slot)) = self.sheet
            && self.tiles.get(&slot).is_none_or(Tile::has_ended)
        {
            self.sheet = None;
        }
    }

    fn begin(&mut self, slot: u8, tile: Tile) {
        self.send(Command::Open { slot, open: tile.open.clone() });
        self.taken.insert(slot);
        self.tiles.insert(slot, tile);
    }

    /// The sessions with something to show: Rebase first, then those on machines.
    pub fn tiles(&self) -> impl Iterator<Item = (u8, &Tile)> {
        let terminals = self.tiles.iter().filter(|(_, tile)| tile.open != Open::Rebase).map(|(slot, tile)| (*slot, tile));
        self.rebase().into_iter().chain(terminals).filter(|(_, tile)| tile.has_begun())
    }

    /// Rebase's session, if it has one.
    pub fn rebase(&self) -> Option<(u8, &Tile)> {
        self.tiles.iter().find(|(_, tile)| tile.open == Open::Rebase).map(|(slot, tile)| (*slot, tile))
    }

    /// Why Rebase couldn't be opened.
    pub fn rebase_failure(&self) -> Option<&str> {
        self.failures.get(&None).map(String::as_str)
    }

    fn open_rebase(&mut self) {
        if !self.ready() || self.rebase().is_some() {
            return;
        }
        match self.free() {
            Some(slot) => {
                self.failures.remove(&None);
                self.begin(slot, Tile { open: Open::Rebase, started: None, state: State::Connecting, unsaved: Vec::new(), ended: None, next: false });
            }
            None => {
                self.failures.insert(None, ALL_IN_USE.to_owned());
            }
        }
    }

    pub fn tile(&self, slot: u8) -> Option<&Tile> {
        self.tiles.get(&slot)
    }

    /// How many sessions run.
    pub fn running(&self) -> usize {
        self.tiles().filter(|(_, tile)| !tile.has_ended()).count()
    }

    pub fn terminal(&self, machine: &str) -> OnMachine<'_> {
        self.on(machine, Kind::Terminal)
    }

    pub fn game(&self, machine: &str) -> OnMachine<'_> {
        self.on(machine, Kind::Game)
    }

    pub fn on(&self, machine: &str, kind: Kind) -> OnMachine<'_> {
        let here = |tile: &Tile| tile.open.machine() == Some(machine) && tile.open.kind() == Some(kind) && !tile.has_ended();
        match self.tiles.iter().find(|(_, tile)| here(tile)) {
            Some((slot, tile)) if tile.state == State::Connecting => OnMachine::Opening(*slot),
            Some((slot, _)) => OnMachine::Running(*slot),
            None => self.failures.get(&Some((machine.to_owned(), kind))).map_or(OnMachine::None, |why| OnMachine::Failed(why)),
        }
    }

    /// Where a machine belongs in the list: those with sessions first, then those that are
    /// there.
    pub fn standing(&self, machine: &Machine) -> u8 {
        match (self.terminal(machine.id()), self.game(machine.id())) {
            (OnMachine::Running(_), _) | (_, OnMachine::Running(_)) => 0,
            _ if machine.connected => 1,
            _ => 2,
        }
    }

    /// The lowest free console.
    pub fn free(&self) -> Option<u8> {
        SLOTS.into_iter().find(|slot| !self.tiles.contains_key(slot) && !self.taken.contains(slot))
    }

    pub fn show(&self, slot: u8) {
        self.send(Command::Show(slot));
    }

    /// Opens a terminal. Nothing happens without a free console; `free` says so before.
    pub fn open(&mut self, machine: &Machine, account: String) {
        // One that ended on the same machine is taken up again, on the console it has.
        let ended = self.tiles.iter_mut().find_map(|(slot, tile)| match &mut tile.open {
            Open::Terminal(login) if login.machine == machine.id() && matches!(tile.state, State::Ended { .. }) => Some((*slot, login)),
            _ => None,
        });
        if let Some((slot, login)) = ended {
            if login.user != account {
                (login.user, login.resume) = (account, None);
            }
            self.reconnect(slot);
        } else if let Some(slot) = self.free() {
            self.failures.remove(&Some((machine.id().to_owned(), Kind::Terminal)));
            let login = Login { machine: machine.id().to_owned(), name: machine.name().to_owned(), user: account, resume: None };
            self.begin(slot, Tile { open: Open::Terminal(login), started: None, state: State::Connecting, unsaved: Vec::new(), ended: None, next: false });
        }
    }

    /// Streams a game. Nothing happens without a free console; `free` says so before.
    pub fn open_game(&mut self, stream: Stream) {
        // One that ended on the same machine is taken up again, on the console it has.
        let ended = self.tiles.iter_mut().find(|(_, tile)| tile.open.place() == Some((stream.machine.clone(), Kind::Game)) && tile.has_ended());
        if let Some((slot, tile)) = ended {
            let slot = *slot;
            tile.open = Open::Game(stream);
            self.reconnect(slot);
        } else if let Some(slot) = self.free() {
            self.failures.remove(&Some((stream.machine.clone(), Kind::Game)));
            self.begin(slot, Tile { open: Open::Game(stream), started: None, state: State::Connecting, unsaved: Vec::new(), ended: None, next: false });
        }
    }

    /// Opens an ended session again, on the same console.
    fn reconnect(&mut self, slot: u8) {
        let Some(tile) = self.tiles.remove(&slot) else { return };
        let State::Ended { why } = tile.state else { return drop(self.tiles.insert(slot, tile)) };
        let next = self.taken.contains(&slot);
        let tile = Tile { state: State::Connecting, started: None, unsaved: Vec::new(), ended: Some(why), next, ..tile };
        if next {
            self.tell(slot, Order::Close);
            self.tiles.insert(slot, tile);
        } else {
            self.begin(slot, tile);
        }
    }

    /// Stops a session from being opened.
    pub fn cancel(&mut self, slot: u8) {
        let Some(tile) = self.tiles.get_mut(&slot) else { return };
        if tile.next {
            // It was not begun. The one before it is on its way out, and is not heard.
            tile.state = State::Ended { why: tile.ended.take().expect("only an ended one waits") };
        } else {
            self.tell(slot, Order::Close);
        }
    }

    /// Puts an ended session away.
    fn close(&mut self, slot: u8) {
        if self.taken.contains(&slot) {
            self.tell(slot, Order::Close);
        }
        self.tiles.remove(&slot);
    }

    /// Ends a session. What runs on the machine can only be ended while it can be reached.
    pub fn end(&self, slot: u8) {
        if let Some(tile) = self.tiles.get(&slot) {
            self.tell(slot, if tile.state == State::Connected { Order::End } else { Order::Close });
        }
    }

    /// Closes every session here. What runs in the terminals goes on on their machines.
    pub fn close_all(&self) {
        for slot in self.tiles.keys() {
            self.tell(*slot, Order::Close);
        }
    }

    /// Enter on a stop of the strip, or a click.
    pub fn choose(&mut self, stop: Stop) {
        match stop {
            Stop::Home => {}
            Stop::Rebase => self.open_rebase(),
            // There is nothing on its console before it is connected.
            Stop::Session(slot) if self.tiles.get(&slot).is_some_and(|tile| tile.state == State::Connecting) => {}
            Stop::Session(slot) => self.show(slot),
            Stop::Reconnect(slot) => self.reconnect(slot),
            Stop::Close(slot) => self.close(slot),
        }
    }

    /// Del: what it asks about first is a session that runs. False if there is nothing to ask.
    pub fn delete(&mut self) -> bool {
        match self.stop() {
            Stop::Home | Stop::Rebase => false,
            Stop::Session(slot) => {
                self.sheet = Some(Sheet::End(slot));
                true
            }
            Stop::Reconnect(slot) | Stop::Close(slot) => {
                self.close(slot);
                false
            }
        }
    }

    fn stops(&self) -> Vec<Vec<Stop>> {
        let of = |(slot, tile): (u8, &Tile)| {
            if tile.has_ended() { vec![Stop::Reconnect(slot), Stop::Close(slot)] } else { vec![Stop::Session(slot)] }
        };
        // Rebase is always there, as the second.
        let is_open = self.rebase().is_some_and(|(_, tile)| tile.has_begun());
        let rebase = (!is_open).then(|| vec![Stop::Rebase]);
        std::iter::once(vec![Stop::Home]).chain(rebase).chain(self.tiles().map(of)).collect()
    }

    /// The stop the keyboard is on, or would be on.
    pub fn stop(&self) -> Stop {
        let Some(at) = self.stop else { return Stop::Home };
        let stops = self.stops();
        if at == Stop::Rebase {
            return stops[1][0];
        }
        if stops.iter().flatten().any(|stop| *stop == at) {
            return at;
        }
        // The same tile, if it has others now.
        stops.iter().find(|tile| tile[0].slot() == at.slot()).map_or(Stop::Home, |tile| tile[0])
    }

    pub fn step_tiles(&mut self, towards: Towards) {
        let tiles = self.stops();
        let flat: Vec<Stop> = tiles.iter().flatten().copied().collect();
        let here = self.stop();
        let at = flat.iter().position(|stop| *stop == here).expect("stop() is one of them");
        let tile = tiles.iter().position(|tile| tile.contains(&here)).expect("and in a tile");
        let to = match towards {
            Towards::Left => flat[at.saturating_sub(1)],
            Towards::Right => *flat.get(at + 1).unwrap_or(&here),
            Towards::Up => tile.checked_sub(COLUMNS).map_or(here, |up| tiles[up][0]),
            Towards::Down => tiles.get(tile + COLUMNS).map_or(here, |down| down[0]),
            Towards::First => flat[0],
            Towards::Last => flat[flat.len() - 1],
        };
        // The keyboard stays on Rebase when it starts and when it ends.
        self.stop = Some(if to == tiles[1][0] { Stop::Rebase } else { to });
    }

    /// The machine the keyboard is on, or would be on, and which of its buttons.
    pub fn row<'m>(&self, machines: &'m [Machine]) -> Option<(&'m Machine, Option<RowButton>)> {
        let there = machines.iter().find(|machine| Some(machine.id()) == self.row.as_deref());
        match there {
            // The other one may have gone meanwhile.
            Some(machine) => {
                let buttons = self.buttons(machine);
                Some((machine, self.in_row.and_then(|at| buttons.iter().find(|b| **b == at).or(buttons.last())).copied()))
            }
            None => machines.first().map(|machine| (machine, None)),
        }
    }

    /// The buttons of a row that do something now, from left to right. The account is there
    /// to change once there is one; before that, Terminal asks for it. Game is there for a
    /// machine with Sunshine.
    pub fn buttons(&self, machine: &Machine) -> Vec<RowButton> {
        if !self.ready() {
            return vec![];
        }
        let mut buttons = match self.terminal(machine.id()) {
            OnMachine::Opening(_) | OnMachine::Running(_) => vec![RowButton::Terminal],
            OnMachine::None | OnMachine::Failed(_) if !can_open(machine) => vec![],
            OnMachine::None | OnMachine::Failed(_) if self.accounts.contains_key(machine.id()) => vec![RowButton::Account, RowButton::Terminal],
            OnMachine::None | OnMachine::Failed(_) => vec![RowButton::Terminal],
        };
        match self.game(machine.id()) {
            OnMachine::Opening(_) | OnMachine::Running(_) => buttons.push(RowButton::Game),
            OnMachine::None | OnMachine::Failed(_) if can_stream(machine) => buttons.push(RowButton::Game),
            OnMachine::None | OnMachine::Failed(_) => {}
        }
        buttons
    }

    /// How far down the list the keyboard is, from 0 to 1.
    pub fn position(&self, machines: &[Machine]) -> f32 {
        let at = self.row(machines).and_then(|(here, _)| machines.iter().position(|m| m.id() == here.id()));
        at.unwrap_or(0) as f32 / machines.len().saturating_sub(1).max(1) as f32
    }

    pub fn step_rows(&mut self, towards: Towards, machines: &[Machine]) {
        let Some((here, button)) = self.row(machines) else { return };
        let at = machines.iter().position(|machine| machine.id() == here.id()).expect("row() is one of them");
        let to = match towards {
            Towards::Left | Towards::Right => {
                // The row itself comes before its buttons.
                let buttons = self.buttons(here);
                let stop = button.map_or(0, |button| 1 + buttons.iter().position(|b| *b == button).expect("row() gives one of them"));
                let next = if towards == Towards::Right { (stop + 1).min(buttons.len()) } else { stop.saturating_sub(1) };
                self.in_row = next.checked_sub(1).map(|i| buttons[i]);
                at
            }
            Towards::Up => at.saturating_sub(1),
            Towards::Down => (at + 1).min(machines.len() - 1),
            Towards::First => 0,
            Towards::Last => machines.len() - 1,
        };
        if to != at {
            self.in_row = None;
        }
        self.row = Some(machines[to].id().to_owned());
    }

    /// Letters go to the next machine whose name starts with them.
    pub fn letters(&mut self, text: &str, machines: &[Machine], now: Instant) {
        let before = self.typed.take().filter(|(_, at)| now.duration_since(*at) < SAME_WORD);
        // The first letter moves on from where the keyboard is; more of them may fit there.
        let first = before.is_none();
        let word = before.map(|(word, _)| word).unwrap_or_default() + &text.to_lowercase();
        let at = self.row(machines).and_then(|(here, _)| machines.iter().position(|m| m.id() == here.id())).unwrap_or(0);
        let (passed, ahead) = machines.split_at((at + usize::from(first)).min(machines.len()));
        let found = ahead.iter().chain(passed).find(|machine| machine.name().to_lowercase().starts_with(&word));
        if let Some(machine) = found {
            self.row = Some(machine.id().to_owned());
            self.in_row = None;
        }
        self.typed = Some((word, now));
    }

    /// A click put it there.
    pub fn at_row(&mut self, machine: &str, button: Option<RowButton>) {
        self.row = Some(machine.to_owned());
        self.in_row = button;
    }

    /// Opens the picker for a machine, on a kind of session.
    pub fn ask(&mut self, machine: &Machine, kind: Kind) {
        let account = self.accounts.get(machine.id()).cloned().unwrap_or_default();
        self.sheet = Some(Sheet::Open { machine: machine.id().to_owned(), kind, account, problem: None, game: Game::None });
    }
}

/// Whether the machine is there and lets Sunday open a terminal.
pub fn can_open(machine: &Machine) -> bool {
    machine.connected && machine.terminal().is_ok()
}

/// Whether the machine is there and streams games.
pub fn can_stream(machine: &Machine) -> bool {
    machine.connected && machine.sunshine().is_some_and(|sunshine| sunshine.is_ok())
}

#[cfg(test)]
pub mod tests {
    use std::sync::mpsc::Receiver;

    use super::*;
    use crate::session::Report;
    use crate::sessions::test_handle;

    pub fn machine(id: &str) -> Machine {
        let json = serde_json::json!({
            "clientId": id, "connected": true, "lastPong": 0, "capabilities": {"login": {"state": "enabled"}},
        });
        serde_json::from_value(json).unwrap()
    }

    pub fn report(id: &str, started: Option<i64>, state: State) -> Report {
        let login = Login { machine: id.into(), name: id.into(), user: "ada".into(), resume: started.map(|_| "t1".into()) };
        Report { open: Open::Terminal(login), started, state, unsaved: Vec::new() }
    }

    fn desk() -> (Desk, Receiver<Command>) {
        let (handle, commands) = test_handle();
        let mut desk = Desk::default();
        desk.hear(Event::Ready { handle, running: vec![] });
        (desk, commands)
    }

    fn said(desk: &mut Desk, slot: u8, id: &str, started: Option<i64>, state: State) {
        desk.hear(Event::Report { slot, report: report(id, started, state) });
    }

    pub fn login(open: Open) -> Login {
        let Open::Terminal(login) = open else { panic!("{open:?}") };
        login
    }

    fn running(desk: &mut Desk, commands: &Receiver<Command>, id: &str) -> u8 {
        desk.open(&machine(id), "ada".into());
        let Ok(Command::Open { slot, .. }) = commands.try_recv() else { panic!("not opened") };
        said(desk, slot, id, Some(1), State::Connected);
        slot
    }

    fn ended(why: &str) -> State {
        State::Ended { why: why.into() }
    }

    #[test]
    fn a_session_from_start_to_end() {
        let (mut desk, commands) = desk();
        desk.open(&machine("studio"), "ada".into());
        let Ok(Command::Open { slot: 2, open }) = commands.try_recv() else { panic!() };
        let open = login(open);
        assert_eq!((open.machine.as_str(), open.user.as_str(), open.resume), ("studio", "ada", None));
        assert_eq!(desk.terminal("studio"), OnMachine::Opening(2));
        assert_eq!(desk.tiles().count(), 0, "there is nothing to switch to yet");

        said(&mut desk, 2, "studio", Some(1), State::Connected);
        assert_eq!((desk.terminal("studio"), desk.running()), (OnMachine::Running(2), 1));
        desk.choose(Stop::Session(2));
        assert_eq!(commands.try_recv(), Ok(Command::Show(2)));

        desk.end(2);
        assert_eq!(commands.try_recv(), Ok(Command::Tell { slot: 2, order: Order::End }));
        said(&mut desk, 2, "studio", Some(1), State::Finished);
        assert_eq!(desk.terminal("studio"), OnMachine::None);
        assert_eq!(desk.free(), Some(3), "its program has the console still");
        desk.hear(Event::Gone(2));
        assert_eq!(desk.free(), Some(2));
    }

    #[test]
    fn a_failure_stays_on_the_row() {
        let (mut desk, commands) = desk();
        desk.open(&machine("studio"), "ada".into());
        said(&mut desk, 2, "studio", None, State::Connecting);
        said(&mut desk, 2, "studio", None, State::Failed { why: "no answer".into() });
        desk.hear(Event::Gone(2));
        assert_eq!(desk.terminal("studio"), OnMachine::Failed("no answer"));
        assert_eq!(desk.tiles().count(), 0);

        // It is forgotten at the next try. One that dies says nothing itself.
        commands.try_recv().unwrap();
        desk.open(&machine("studio"), "ada".into());
        assert_eq!(desk.terminal("studio"), OnMachine::Opening(2));
        desk.hear(Event::Gone(2));
        assert_eq!(desk.terminal("studio"), OnMachine::Failed(STOPPED));
    }

    #[test]
    fn an_ended_one_opens_again_on_its_key() {
        let (mut desk, commands) = desk();
        running(&mut desk, &commands, "attic");
        let slot = running(&mut desk, &commands, "studio");
        assert_eq!(slot, 3);
        said(&mut desk, 3, "studio", Some(1), ended("no answer"));
        assert_eq!((desk.running(), desk.tiles().count()), (1, 2));
        assert_eq!(desk.terminal("studio"), OnMachine::None, "another can be opened");

        // Its program waits for somebody to have read why, so it has to go first.
        desk.choose(Stop::Reconnect(3));
        assert_eq!(commands.try_recv(), Ok(Command::Tell { slot: 3, order: Order::Close }));
        said(&mut desk, 3, "studio", Some(1), State::Finished);
        assert!(commands.try_recv().is_err());
        desk.hear(Event::Gone(3));
        let Ok(Command::Open { slot: 3, open }) = commands.try_recv() else { panic!() };
        assert_eq!(login(open).resume.as_deref(), Some("t1"));
        assert_eq!((desk.terminal("studio"), desk.tiles().count()), (OnMachine::Opening(3), 2), "the tile stays");

        // Cancelled while it waits, it is the ended one again.
        desk.hear(Event::Report { slot: 3, report: report("studio", Some(1), ended("later")) });
        desk.choose(Stop::Reconnect(3));
        desk.cancel(3);
        assert_eq!(commands.try_recv(), Ok(Command::Tell { slot: 3, order: Order::Close }));
        said(&mut desk, 3, "studio", Some(1), State::Finished);
        desk.hear(Event::Gone(3));
        assert_eq!(desk.tile(3).unwrap().state, ended("later"));
        desk.choose(Stop::Reconnect(3));
        assert!(matches!(commands.try_recv(), Ok(Command::Open { slot: 3, .. })));

        // It doesn't work, and the tile says so.
        said(&mut desk, 3, "studio", None, State::Failed { why: "still no answer".into() });
        desk.hear(Event::Gone(3));
        assert_eq!(desk.tile(3).unwrap().state, ended("still no answer"));

        // Now nothing is in the way.
        desk.choose(Stop::Reconnect(3));
        assert!(matches!(commands.try_recv(), Ok(Command::Open { slot: 3, .. })));
        desk.cancel(3);
        assert_eq!(commands.try_recv(), Ok(Command::Tell { slot: 3, order: Order::Close }));
        said(&mut desk, 3, "studio", None, State::Finished);
        assert_eq!(desk.tile(3).unwrap().state, ended("still no answer"));
        desk.hear(Event::Gone(3));
        desk.choose(Stop::Close(3));
        assert!(commands.try_recv().is_err(), "there is nobody to tell");
        assert_eq!((desk.tiles().count(), desk.free()), (1, Some(3)));
    }

    #[test]
    fn opening_takes_up_the_ended_one() {
        let (mut desk, commands) = desk();
        running(&mut desk, &commands, "studio");
        desk.hear(Event::Gone(2));
        assert_eq!(desk.tile(2).unwrap().state, ended(STOPPED));
        desk.open(&machine("studio"), "ada".into());
        assert!(matches!(commands.try_recv(), Ok(Command::Open { slot: 2, open }) if login(open.clone()).resume.as_deref() == Some("t1")));
        desk.hear(Event::Gone(2));
        assert_eq!(desk.tile(2).unwrap().state, ended(STOPPED));
        // Another account has nothing to go back to there.
        desk.open(&machine("studio"), "root".into());
        assert!(matches!(commands.try_recv(), Ok(Command::Open { slot: 2, open }) if { let open = login(open.clone()); open.resume.is_none() && open.user == "root" }));
    }

    /// Home was started again.
    #[test]
    fn finds_what_runs() {
        let (handle, commands) = test_handle();
        let mut desk = Desk::default();
        assert!(desk.buttons(&machine("studio")).is_empty());
        desk.hear(Event::Ready { handle, running: vec![2, 4] });
        assert_eq!((desk.free(), desk.running()), (Some(3), 0));
        let lost = State::Reconnecting { since: 5, why: "no answer".into() };
        said(&mut desk, 4, "studio", Some(1), lost);
        assert_eq!(desk.terminal("studio"), OnMachine::Running(4));
        desk.end(4);
        assert_eq!(commands.try_recv(), Ok(Command::Tell { slot: 4, order: Order::Close }), "the machine can't hear");
        desk.hear(Event::Gone(2));
        assert_eq!(desk.free(), Some(2));
    }

    fn rebase_says(desk: &mut Desk, slot: u8, started: Option<i64>, state: State) {
        desk.hear(Event::Report { slot, report: Report { open: Open::Rebase, started, state, unsaved: Vec::new() } });
    }

    #[test]
    fn rebase_from_start_to_end() {
        let (mut desk, commands) = desk();
        running(&mut desk, &commands, "studio");
        desk.step_tiles(Towards::Right);
        desk.choose(desk.stop());
        assert_eq!(commands.try_recv(), Ok(Command::Open { slot: 3, open: Open::Rebase }));
        desk.choose(Stop::Rebase);
        assert!(commands.try_recv().is_err(), "it is being opened already");
        assert_eq!((desk.stop(), desk.running()), (Stop::Rebase, 1));
        rebase_says(&mut desk, 3, None, State::Connecting);
        rebase_says(&mut desk, 3, Some(1), State::Connected);
        assert_eq!((desk.stop(), desk.running()), (Stop::Session(3), 2));
        let order: Vec<u8> = desk.tiles().map(|(slot, _)| slot).collect();
        assert_eq!(order, [3, 2], "its place is the second, whatever its key");
        desk.choose(desk.stop());
        assert_eq!(commands.try_recv(), Ok(Command::Show(3)));
        desk.end(3);
        assert_eq!(commands.try_recv(), Ok(Command::Tell { slot: 3, order: Order::End }));
        rebase_says(&mut desk, 3, Some(1), State::Finished);
        desk.hear(Event::Gone(3));
        assert_eq!((desk.stop(), desk.rebase_failure()), (Stop::Rebase, None));

        // It crashes, and opens again on its key.
        desk.choose(Stop::Rebase);
        rebase_says(&mut desk, 3, Some(2), ended("it crashed"));
        desk.hear(Event::Gone(3));
        assert_eq!((desk.stop(), desk.running()), (Stop::Reconnect(3), 1));
        commands.try_recv().unwrap();
        desk.choose(Stop::Reconnect(3));
        assert_eq!(commands.try_recv(), Ok(Command::Open { slot: 3, open: Open::Rebase }));
        // Machines know nothing of it.
        assert_eq!(desk.terminal("studio"), OnMachine::Running(2));
    }

    #[test]
    fn why_rebase_cannot_be_opened() {
        let (mut desk, commands) = desk();
        desk.choose(Stop::Rebase);
        rebase_says(&mut desk, 2, None, State::Failed { why: "no screen".into() });
        desk.hear(Event::Gone(2));
        assert_eq!((desk.rebase_failure(), desk.tiles().count()), (Some("no screen"), 0));
        commands.try_recv().unwrap();
        for n in 0..10 {
            running(&mut desk, &commands, &n.to_string());
        }
        desk.choose(Stop::Rebase);
        assert_eq!((desk.rebase_failure(), commands.try_recv().is_err()), (Some(ALL_IN_USE), true));
        desk.hear(Event::Report { slot: 2, report: report("0", Some(1), State::Finished) });
        desk.hear(Event::Gone(2));
        desk.choose(Stop::Rebase);
        assert_eq!(desk.rebase_failure(), None);
    }

    #[test]
    fn there_are_ten() {
        let (mut desk, commands) = desk();
        for n in 0..10 {
            assert_eq!(running(&mut desk, &commands, &n.to_string()), n + 2);
        }
        assert_eq!(desk.free(), None);
        desk.open(&machine("eleventh"), "ada".into());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn arrows_in_the_strip() {
        let (mut desk, commands) = desk();
        for id in ["a", "b", "c", "d", "e"] {
            running(&mut desk, &commands, id);
        }
        said(&mut desk, 3, "b", Some(1), ended("no answer"));
        let mut go = |towards| {
            desk.step_tiles(towards);
            desk.stop()
        };
        use Stop::*;
        assert_eq!(go(Towards::Left), Home);
        assert_eq!(go(Towards::Right), Rebase);
        let right: Vec<Stop> = (0..4).map(|_| go(Towards::Right)).collect();
        assert_eq!(right, [Session(2), Reconnect(3), Stop::Close(3), Session(4)]);
        assert_eq!(go(Towards::Down), Session(4), "nothing is below it");
        assert_eq!(go(Towards::Last), Session(6));
        assert_eq!(go(Towards::Up), Session(2));
        assert_eq!(go(Towards::Down), Session(6));
        assert_eq!(go(Towards::Left), Session(5));
        assert_eq!(go(Towards::Up), Rebase);
        assert_eq!(go(Towards::Last), Session(6));

        // Del asks about one that runs, and puts an ended one away at once.
        assert!(desk.delete());
        assert_eq!(desk.sheet, Some(Sheet::End(6)));
        said(&mut desk, 6, "e", Some(1), ended("no answer"));
        assert_eq!(desk.sheet, None);
        assert_eq!(desk.stop(), Reconnect(6));
        assert!(!desk.delete());
        assert_eq!((desk.tile(6), desk.stop()), (None, Home));
    }

    #[test]
    fn arrows_and_letters_in_the_list() {
        let (mut desk, _commands) = desk();
        let offline: Machine = serde_json::from_str(r#"{"clientId":"stable","connected":false,"lastPong":0}"#).unwrap();
        let machines = [machine("attic"), machine("Studio"), offline];
        let at = |desk: &Desk| desk.row(&machines).map(|(machine, button)| (machine.name().to_owned(), button)).unwrap();
        let is = |name: &str, button| (name.to_owned(), button);
        assert_eq!(at(&desk), is("attic", None));
        desk.step_rows(Towards::Right, &machines);
        assert_eq!(at(&desk), is("attic", Some(RowButton::Terminal)));
        desk.step_rows(Towards::Down, &machines);
        assert_eq!(at(&desk), is("Studio", None));
        desk.step_rows(Towards::Last, &machines);
        desk.step_rows(Towards::Right, &machines);
        assert_eq!(at(&desk), is("stable", None), "its button does nothing");

        // Once there is an account, there is a button to change it.
        desk.accounts.insert("attic".into(), "ada".into());
        desk.step_rows(Towards::First, &machines);
        let mut go = |towards| {
            desk.step_rows(towards, &machines);
            at(&desk).1
        };
        let right = [Some(RowButton::Account), Some(RowButton::Terminal), Some(RowButton::Terminal)];
        assert_eq!([(); 3].map(|()| go(Towards::Right)), right);
        assert_eq!([(); 3].map(|()| go(Towards::Left)), [Some(RowButton::Account), None, None]);
        desk.step_rows(Towards::Last, &machines);

        let now = Instant::now();
        desk.letters("s", &machines, now);
        assert_eq!(at(&desk), is("Studio", None), "round to the next");
        desk.letters("t", &machines, now);
        assert_eq!(at(&desk), is("Studio", None));
        desk.letters("a", &machines, now);
        assert_eq!(at(&desk), is("stable", None));
        desk.letters("a", &machines, now + SAME_WORD);
        assert_eq!(at(&desk), is("attic", None));
    }
}
