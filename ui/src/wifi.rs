//! The thread that knows about Wi-Fi. It watches iwd over D-Bus, joins networks, and
//! answers when iwd asks for a password. It reports with `Event`s and takes `Command`s.
//!
//! iwd keeps the passwords (in /var/lib/iwd) and reconnects to networks it knows by
//! itself. Nothing here stores one.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded};
use iced::futures::future::{BoxFuture, join};
use iced::futures::stream::FuturesUnordered;
use iced::futures::{FutureExt, Stream, StreamExt, select_biased, stream};
use serde::Serialize;
use zbus::message::{Header, Type};
use zbus::names::OwnedUniqueName;
use zbus::wire::DynamicType;
use zbus::{Connection, DBusError, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant, interface};

use crate::threads::AbortOnPanic;

const SERVICE: &str = "net.connman.iwd";
const AGENT_MANAGER: &str = "net.connman.iwd.AgentManager";
const DEVICE: &str = "net.connman.iwd.Device";
const STATION: &str = "net.connman.iwd.Station";
const NETWORK: &str = "net.connman.iwd.Network";
const KNOWN_NETWORK: &str = "net.connman.iwd.KnownNetwork";
const BUS: &str = "org.freedesktop.DBus";

/// Where iwd finds the part of this program that answers with passwords.
const AGENT_PATH: &str = "/sunday/wifi";

/// While the person is choosing, networks are looked for this often.
const LOOK_EVERY: Duration = Duration::from_secs(10);

/// iwd drops a network it was told to forget a moment after it says so.
const FORGETS_WITHIN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Wi-Fi can't be used; the sentence says why.
    Unavailable(String),
    On(Station),
}

/// The Wi-Fi adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    pub link: Link,
    pub networks: Vec<Network>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Offline,
    Connecting,
    Online,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    /// iwd's object path: the same for as long as the network is in range.
    pub id: String,
    pub name: String,
    pub security: Security,
    /// iwd has joined it before and can again without asking.
    pub known: bool,
    pub signal: Signal,
    pub link: Link,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    /// One password for everybody (WPA2 or WPA3 Personal).
    Password,
    /// An account for each person (802.1X).
    Enterprise,
    Wep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Signal {
    Weak,
    Fair,
    Good,
    Strong,
}

impl Signal {
    /// From hundredths of a dBm, with the steps iwd's own client uses (client/station.c).
    fn from_iwd(level: i16) -> Signal {
        match level {
            -6000.. => Signal::Strong,
            -6700.. => Signal::Good,
            -7500.. => Signal::Fair,
            _ => Signal::Weak,
        }
    }
}

/// Never printed, so that it can't end up in a log.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(pub String);

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(…)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A network in the list, by its id.
    Listed(String),
    /// A network that doesn't broadcast its name.
    Hidden(String),
}

#[derive(Debug, Clone)]
pub enum Command {
    /// The person is looking at the list, or has stopped.
    Look(bool),
    /// Join this network. The answer comes with the same number.
    Join { number: u32, target: Target, password: Option<Password> },
    /// Stop joining. iwd then joins nothing by itself until it is told to again.
    Cancel,
}

#[derive(Debug, Clone)]
pub enum Event {
    Ready(Handle),
    State(State),
    Answer { number: u32, result: Result<(), JoinError> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinError {
    /// iwd has no password that works, and wasn't given one.
    NeedsPassword,
    /// Not something a password can be.
    Malformed,
    /// No hidden network with that name answered.
    NotFound,
    /// A hidden network iwd already knows.
    AlreadyKnown,
    /// It didn't work. iwd gives the same answer for a wrong password as for a network
    /// that stopped answering.
    Failed,
    Other(String),
}

#[derive(Debug, Clone)]
pub struct Handle(UnboundedSender<Command>);

impl Handle {
    pub fn send(&self, command: Command) {
        self.0.unbounded_send(command).expect("the Wi-Fi thread runs as long as the program");
    }
}

/// A handle with nothing behind it but the other end of its queue.
#[cfg(test)]
pub fn test_handle() -> (Handle, UnboundedReceiver<Command>) {
    let (sender, receiver) = unbounded();
    (Handle(sender), receiver)
}

/// Starts the thread and returns its events.
pub fn start() -> impl Stream<Item = Event> + use<> {
    let (events, stream) = unbounded();
    thread::Builder::new()
        .name("wifi".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            async_io::block_on(async {
                let bus = Connection::system().await.unwrap_or_else(|e| panic!("cannot reach the system D-Bus: {e}"));
                watch(bus, events).await.unwrap_or_else(|e| panic!("cannot watch Wi-Fi over D-Bus: {e}"));
            })
        })
        .expect("cannot start the Wi-Fi thread");
    stream
}

/// Runs until the bus goes away, which is an error.
async fn watch(bus: Connection, events: UnboundedSender<Event>) -> zbus::Result<()> {
    let from_iwd = MatchRule::builder().msg_type(Type::Signal).sender(SERVICE).build()?;
    let iwd_itself = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(BUS)
        .interface(BUS)
        .member("NameOwnerChanged")
        .add_arg(SERVICE)
        .build()?;
    let mut signals = stream::select(
        MessageStream::for_match_rule(from_iwd, &bus, None).await?,
        MessageStream::for_match_rule(iwd_itself, &bus, None).await?,
    );

    let question = Question::default();
    bus.object_server().at(AGENT_PATH, Agent(question.clone())).await?;

    let (sender, commands) = unbounded();
    let _ = events.unbounded_send(Event::Ready(Handle(sender)));
    let watcher = Watcher { bus, events, question, registered: None, station: None, looking: false, due: false };

    // A queue of signals nobody reads would hold up the answers to our own calls, so one
    // half only empties it. Any number of signals is one reason to look again.
    let (mut changed, changes) = mpsc::channel(1);
    let drain = async move {
        while let Some(signal) = signals.next().await {
            signal?;
            let _ = changed.try_send(());
        }
        Err(zbus::Error::Failure("the connection to D-Bus has ended".to_owned()))
    };
    let (drained, ()) = join(drain, watcher.run(commands, changes)).await;
    drained
}

type Calls = FuturesUnordered<BoxFuture<'static, Done>>;

/// A call to iwd that took its time.
enum Done {
    Join { number: u32, result: zbus::Result<Message> },
    Scan(zbus::Result<Message>),
}

struct Watcher {
    bus: Connection,
    events: UnboundedSender<Event>,
    question: Question,
    /// The iwd that knows our agent.
    registered: Option<OwnedUniqueName>,
    /// The adapter's object path.
    station: Option<OwnedObjectPath>,
    /// The person is looking at the list.
    looking: bool,
    /// It's time to look for networks again.
    due: bool,
}

impl Watcher {
    /// The screen only goes away when the program ends.
    fn tell(&self, event: Event) {
        let _ = self.events.unbounded_send(event);
    }

    /// Ends with the stream of changes.
    async fn run(mut self, mut commands: UnboundedReceiver<Command>, mut changes: mpsc::Receiver<()>) {
        let mut calls = Calls::new();
        let mut told = None;
        let mut clock = StreamExt::fuse(async_io::Timer::interval(LOOK_EVERY));
        loop {
            let state = self.read().await.unwrap_or_else(|e| {
                log::error!("asking iwd: {e}");
                self.registered = None;
                self.station = None;
                State::Unavailable(format!("The Wi-Fi service didn't answer: {e}"))
            });
            if told.as_ref() != Some(&state) {
                self.tell(Event::State(state.clone()));
                told = Some(state);
            }
            if self.looking && self.due && calls.is_empty()
                && let Some(station) = self.station.clone()
            {
                self.due = false;
                let bus = self.bus.clone();
                calls.push(async move { Done::Scan(call(&bus, &station, STATION, "Scan", &()).await) }.boxed());
            }
            select_biased! {
                // First, so that a join is on its way before the next command is read.
                done = calls.select_next_some() => self.done(done),
                command = commands.select_next_some() => self.obey(command, &calls).await,
                change = changes.next() => if change.is_none() { return },
                _ = clock.select_next_some() => self.due = true,
            }
        }
    }

    async fn obey(&mut self, command: Command, calls: &Calls) {
        match command {
            Command::Look(looking) => {
                self.looking = looking;
                self.due = looking;
            }
            Command::Join { number, target, password } => {
                let Some(station) = self.station.clone() else {
                    let result = Err(JoinError::Other("Wi-Fi went away".to_owned()));
                    return self.tell(Event::Answer { number, result });
                };
                let new_password = password.is_some();
                self.question.ask(number, password);
                let (bus, question) = (self.bus.clone(), self.question.clone());
                calls.push(
                    async move {
                        let result = match target {
                            Target::Listed(id) if new_password => join_anew(&bus, &station, &id, &question, number).await,
                            Target::Listed(id) => call(&bus, &id, NETWORK, "Connect", &()).await,
                            Target::Hidden(name) => call(&bus, &station, STATION, "ConnectHiddenNetwork", &name).await,
                        };
                        Done::Join { number, result }
                    }
                    .boxed(),
                );
            }
            Command::Cancel => {
                self.question.withdraw();
                if let Some(station) = &self.station
                    && let Err(e) = call(&self.bus, station, STATION, "Disconnect", &()).await
                {
                    log::warn!("stopping the join: {e}");
                }
            }
        }
    }

    fn done(&self, done: Done) {
        match done {
            // iwd may be looking already, or joining.
            Done::Scan(Err(e)) if error_name(&e) == Some("net.connman.iwd.InProgress") => {}
            Done::Scan(Err(e)) => log::warn!("looking for networks: {e}"),
            Done::Scan(Ok(_)) => {}
            Done::Join { number, result } => {
                let unanswered = self.question.settle(number);
                let result = result.map(|_| ()).map_err(|e| {
                    log::warn!("joining: {e}");
                    join_error(&e, unanswered)
                });
                self.tell(Event::Answer { number, result });
            }
        }
    }

    /// Everything the screen needs, read afresh.
    async fn read(&mut self) -> zbus::Result<State> {
        let owner = call(&self.bus, "/org/freedesktop/DBus", BUS, "GetNameOwner", &SERVICE).await;
        let owner: OwnedUniqueName = match owner {
            Ok(answer) => answer.body().deserialize()?,
            Err(zbus::Error::FDO(e)) if matches!(*e, zbus::fdo::Error::NameHasNoOwner(_)) => {
                self.registered = None;
                self.station = None;
                return Ok(State::Unavailable("The Wi-Fi service isn't running.".to_owned()));
            }
            Err(e) => return Err(e),
        };
        if self.registered.as_ref() != Some(&owner) {
            self.question.trust(owner.clone());
            let path = OwnedObjectPath::try_from(AGENT_PATH)?;
            call(&self.bus, "/net/connman/iwd", AGENT_MANAGER, "RegisterAgent", &path).await?;
            self.registered = Some(owner);
        }

        let objects = objects(&self.bus).await?;
        let station = objects.iter().filter_map(|(path, of)| Some((path, of.get(STATION)?))).min_by_key(|(path, _)| path.as_str());
        let Some((path, station)) = station else {
            self.station = None;
            let off = objects.values().filter_map(|of| of.get(DEVICE)).any(|device| matches!(flag(device, "Powered"), Ok(false)));
            let why = if off { "Wi-Fi is turned off." } else { "Sunday can't find a Wi-Fi adapter." };
            return Ok(State::Unavailable(why.to_owned()));
        };
        self.station = Some(path.clone());

        let link = match text(station, "State")? {
            "connected" | "roaming" => Link::Online,
            "connecting" => Link::Connecting,
            "disconnected" | "disconnecting" => Link::Offline,
            other => return Err(unexpected(format!("the state \"{other}\""))),
        };
        // Set from the moment iwd starts to join.
        let current = match station.get("ConnectedNetwork") {
            Some(value) => Some(OwnedObjectPath::try_from(value.clone())?),
            None => None,
        };
        let answer = call(&self.bus, path, STATION, "GetOrderedNetworks", &()).await?;
        let order: Vec<(OwnedObjectPath, i16)> = answer.body().deserialize()?;
        let mut networks = Vec::new();
        for (id, level) in order {
            // Found since the objects were read: its signal will bring us back here.
            let Some(network) = objects.get(&id).and_then(|of| of.get(NETWORK)) else { continue };
            networks.push(Network {
                name: text(network, "Name")?.to_owned(),
                security: match text(network, "Type")? {
                    "open" => Security::Open,
                    "psk" => Security::Password,
                    "8021x" => Security::Enterprise,
                    "wep" => Security::Wep,
                    other => return Err(unexpected(format!("the network type \"{other}\""))),
                },
                known: network.contains_key("KnownNetwork"),
                signal: Signal::from_iwd(level),
                link: if current.as_ref() == Some(&id) { link } else { Link::Offline },
                id: id.to_string(),
            });
        }
        // The order of the design: connected, known, then by strength. By name within
        // that, so that rows don't change places at every small change in signal.
        networks.sort_by_cached_key(|n| {
            (n.link == Link::Offline, !n.known, std::cmp::Reverse(n.signal), n.name.to_lowercase(), n.id.clone())
        });
        Ok(State::On(Station { link, networks }))
    }
}

/// Joins with a password the person just typed. iwd doesn't ask for it while it has a
/// saved one, and after a failed WPA3 join it goes on using that, so a changed password
/// could never be put right. It has to forget the network first.
async fn join_anew(bus: &Connection, station: &str, id: &str, question: &Question, number: u32) -> zbus::Result<Message> {
    let mut hidden = None;
    if let Some((path, known)) = known(bus, id).await? {
        if flag(&known, "Hidden")? {
            hidden = Some(text(&known, "Name")?.to_owned());
        }
        call(bus, &path, KNOWN_NETWORK, "Forget", &()).await?;
        let since = Instant::now();
        while known_still(bus, id).await? {
            if since.elapsed() > FORGETS_WITHIN {
                return Err(zbus::Error::Failure("iwd didn't forget the old password".to_owned()));
            }
            async_io::Timer::after(Duration::from_millis(50)).await;
        }
        if !question.stands(number) {
            return Err(zbus::Error::Failure("stopped".to_owned()));
        }
    }
    match hidden {
        // It left the list, and joined any other way iwd wouldn't save that it's hidden.
        Some(name) => call(bus, station, STATION, "ConnectHiddenNetwork", &name).await,
        None => call(bus, id, NETWORK, "Connect", &()).await,
    }
}

async fn objects(bus: &Connection) -> zbus::Result<Objects> {
    call(bus, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &()).await?.body().deserialize()
}

/// What iwd has saved about this network.
async fn known(bus: &Connection, id: &str) -> zbus::Result<Option<(OwnedObjectPath, Properties)>> {
    let mut objects = objects(bus).await?;
    let Some(path) = known_path(&objects, id) else { return Ok(None) };
    let path = OwnedObjectPath::try_from(path.clone())?;
    let saved = objects.remove(&path).and_then(|mut of| of.remove(KNOWN_NETWORK));
    let saved = saved.ok_or_else(|| zbus::Error::Failure(format!("iwd left out {path}")))?;
    Ok(Some((path, saved)))
}

async fn known_still(bus: &Connection, id: &str) -> zbus::Result<bool> {
    Ok(known_path(&objects(bus).await?, id).is_some())
}

fn known_path<'a>(objects: &'a Objects, id: &str) -> Option<&'a OwnedVariant> {
    objects.iter().find(|(path, _)| path.as_str() == id)?.1.get(NETWORK)?.get("KnownNetwork")
}

type Properties = HashMap<String, OwnedVariant>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Properties>>;

/// Calls the owner of the interface: the bus itself, or iwd.
async fn call<B>(bus: &Connection, path: &str, interface: &str, method: &str, body: &B) -> zbus::Result<Message>
where
    B: Serialize + DynamicType,
{
    let service = if interface == BUS { BUS } else { SERVICE };
    bus.call_method(Some(service), path, Some(interface), method, body).await
}

fn unexpected(what: String) -> zbus::Error {
    zbus::Error::Failure(format!("iwd reports {what}, which Sunday doesn't know"))
}

fn property<'a>(of: &'a Properties, name: &str) -> zbus::Result<&'a OwnedVariant> {
    of.get(name).ok_or_else(|| zbus::Error::Failure(format!("iwd left out {name}")))
}

fn text<'a>(of: &'a Properties, name: &str) -> zbus::Result<&'a str> {
    property(of, name)?.try_into()
}

fn flag(of: &Properties, name: &str) -> zbus::Result<bool> {
    property(of, name)?.try_into()
}

fn error_name(error: &zbus::Error) -> Option<&str> {
    match error {
        zbus::Error::MethodError(name, _, _) => Some(name.as_str()),
        _ => None,
    }
}

/// `unanswered`: iwd asked for a password and there was none to give.
fn join_error(error: &zbus::Error, unanswered: bool) -> JoinError {
    if unanswered {
        return JoinError::NeedsPassword;
    }
    match error_name(error) {
        Some("net.connman.iwd.InvalidFormat") => JoinError::Malformed,
        Some("net.connman.iwd.NotFound") => JoinError::NotFound,
        Some("net.connman.iwd.AlreadyProvisioned") => JoinError::AlreadyKnown,
        Some("net.connman.iwd.Failed") => JoinError::Failed,
        _ => JoinError::Other(error.to_string()),
    }
}

/// What iwd is told when it asks for a password.
#[derive(Clone, Default)]
struct Question(Arc<Mutex<Asked>>);

#[derive(Default)]
struct Asked {
    /// The only one who may ask.
    iwd: Option<OwnedUniqueName>,
    /// The join it is about.
    number: u32,
    password: Option<Password>,
    /// iwd asked and there was no password.
    unanswered: bool,
}

impl Question {
    fn lock(&self) -> std::sync::MutexGuard<'_, Asked> {
        self.0.lock().expect("nothing panics while holding this")
    }

    fn trust(&self, iwd: OwnedUniqueName) {
        self.lock().iwd = Some(iwd);
    }

    fn ask(&self, number: u32, password: Option<Password>) {
        let mut asked = self.lock();
        asked.number = number;
        asked.password = password;
        asked.unanswered = false;
    }

    /// The person stopped the join.
    fn withdraw(&self) {
        let mut asked = self.lock();
        asked.number = 0;
        asked.password = None;
    }

    fn stands(&self, number: u32) -> bool {
        self.lock().number == number
    }

    /// The join is over: forgets its password, and says whether one was missing.
    fn settle(&self, number: u32) -> bool {
        let mut asked = self.lock();
        if asked.number != number {
            return false;
        }
        asked.password = None;
        std::mem::take(&mut asked.unanswered)
    }
}

#[derive(Debug, DBusError)]
#[zbus(prefix = "net.connman.iwd.Agent.Error")]
enum AgentError {
    #[zbus(error)]
    Bus(zbus::Error),
    Canceled(String),
}

struct Agent(Question);

#[interface(name = "net.connman.iwd.Agent")]
impl Agent {
    fn request_passphrase(&self, _network: OwnedObjectPath, #[zbus(header)] header: Header<'_>) -> Result<String, AgentError> {
        let mut asked = self.0.lock();
        if header.sender().map(|s| s.as_str()) != asked.iwd.as_ref().map(|s| s.as_str()) {
            return Err(AgentError::Canceled("not iwd".to_owned()));
        }
        match &asked.password {
            Some(Password(password)) => Ok(password.clone()),
            None => {
                asked.unanswered = true;
                Err(AgentError::Canceled("no password yet".to_owned()))
            }
        }
    }

    fn cancel(&self, reason: String) {
        log::info!("iwd no longer needs the password: {reason}");
    }

    fn release(&self) {
        log::info!("iwd is stopping");
    }
}

/// Whether a network cable is plugged in and the other end answers. `classes` is
/// /sys/class/net.
pub fn cable_connected(classes: &Path) -> bool {
    const ETHERNET: &str = "1";
    let entries = fs::read_dir(classes).unwrap_or_else(|e| panic!("cannot read {}: {e}", classes.display()));
    entries.filter_map(Result::ok).map(|entry| entry.path()).any(|interface| {
        // An interface can go away while it is being read, and one that is down has no
        // carrier to read: neither is a connected cable.
        let is = |file: &str, value: &str| fs::read_to_string(interface.join(file)).is_ok_and(|text| text.trim() == value);
        // Only real hardware has `device`, and only Wi-Fi has `phy80211`.
        interface.join("device").exists() && !interface.join("phy80211").exists() && is("type", ETHERNET) && is("carrier", "1")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_iwd::{FakeIwd, FakeNetwork};
    use crate::testing::{Bus, temporary_directory};

    struct Scene {
        bus: Bus,
        iwd: FakeIwd,
        /// Dropping it would end iwd.
        _theirs: Connection,
        events: UnboundedReceiver<Event>,
        handle: Handle,
        number: u32,
        /// The last state heard of. It can come before or after the answer to a join.
        station: Option<Station>,
    }

    impl Scene {
        /// Starts the thread's work, and then an iwd with these networks: iwd may well
        /// come up later than the screen.
        async fn new(name: &str, networks: Vec<FakeNetwork>, adapter: bool) -> Scene {
            let bus = Bus::start(name);
            let ours = bus.connect().await;
            let (sender, mut events) = unbounded();
            thread::spawn(move || async_io::block_on(watch(ours, sender)));
            let Event::Ready(handle) = soon(&mut events).await else { panic!("not ready") };
            let Event::State(State::Unavailable(why)) = soon(&mut events).await else { panic!("there is no iwd yet") };
            assert_eq!(why, "The Wi-Fi service isn't running.");
            let theirs = bus.connect().await;
            let iwd = FakeIwd::start(&theirs, networks, adapter, Duration::from_millis(50)).await.unwrap();
            Scene { bus, iwd, _theirs: theirs, events, handle, number: 0, station: None }
        }

        async fn next(&mut self) -> Event {
            let event = soon(&mut self.events).await;
            if let Event::State(State::On(station)) = &event {
                self.station = Some(station.clone());
            }
            event
        }

        /// Waits until the last state looks like this.
        async fn until(&mut self, like: impl Fn(&Station) -> bool) -> Station {
            while !self.station.as_ref().is_some_and(&like) {
                self.next().await;
            }
            self.station.clone().unwrap()
        }

        async fn join(&mut self, target: Target, password: Option<&str>) -> Result<(), JoinError> {
            self.number += 1;
            let password = password.map(|p| Password(p.to_owned()));
            self.handle.send(Command::Join { number: self.number, target, password });
            self.answer().await
        }

        async fn answer(&mut self) -> Result<(), JoinError> {
            loop {
                if let Event::Answer { number, result } = self.next().await
                    && number == self.number
                {
                    return result;
                }
            }
        }
    }

    async fn soon(events: &mut UnboundedReceiver<Event>) -> Event {
        let mut late = FutureExt::fuse(async_io::Timer::after(Duration::from_secs(5)));
        select_biased! {
            event = events.next() => event.expect("the thread's work has ended"),
            _ = late => panic!("nothing happened for 5 seconds"),
        }
    }

    fn networks() -> Vec<FakeNetwork> {
        vec![
            FakeNetwork::new("Weak", "open", -8000, ""),
            FakeNetwork::new("Bramble", "psk", -6300, "correct horse"),
            FakeNetwork::new("Strong", "psk", -4000, "correct horse"),
            FakeNetwork { known: true, ..FakeNetwork::new("Known", "psk", -7200, "correct horse") },
            FakeNetwork::new("Campus", "8021x", -5000, ""),
            FakeNetwork { hidden: true, ..FakeNetwork::new("Attic", "psk", -5000, "correct horse") },
        ]
    }

    fn listed(station: &Station, name: &str) -> Target {
        Target::Listed(station.networks.iter().find(|n| n.name == name).unwrap().id.clone())
    }

    #[test]
    fn lists_networks_in_the_designs_order() {
        async_io::block_on(async {
            let mut scene = Scene::new("order", networks(), true).await;
            let station = scene.until(|_| true).await;
            assert_eq!(station.link, Link::Offline);
            let rows: Vec<_> = station.networks.iter().map(|n| (n.name.as_str(), n.security, n.known, n.signal)).collect();
            assert_eq!(rows, [
                ("Known", Security::Password, true, Signal::Fair),
                ("Campus", Security::Enterprise, false, Signal::Strong),
                ("Strong", Security::Password, false, Signal::Strong),
                ("Bramble", Security::Password, false, Signal::Good),
                ("Weak", Security::Open, false, Signal::Weak),
            ]);
        });
    }

    #[test]
    fn joins_with_the_right_password_only() {
        async_io::block_on(async {
            let mut scene = Scene::new("password", networks(), true).await;
            let station = scene.until(|_| true).await;
            let bramble = || listed(&station, "Bramble");
            assert_eq!(scene.join(bramble(), None).await, Err(JoinError::NeedsPassword));
            assert_eq!(scene.join(bramble(), Some("short")).await, Err(JoinError::Malformed));
            assert_eq!(scene.join(bramble(), Some("wrong horse")).await, Err(JoinError::Failed));
            assert_eq!(scene.join(bramble(), Some("correct horse")).await, Ok(()));
            let station = scene.until(|s| s.link == Link::Online).await;
            assert_eq!((station.networks[0].name.as_str(), station.networks[0].link), ("Bramble", Link::Online));
            assert!(station.networks[0].known);
            // The password isn't kept for the next question.
            assert_eq!(scene.join(listed(&station, "Strong"), None).await, Err(JoinError::NeedsPassword));
        });
    }

    #[test]
    fn joins_without_a_password_where_none_is_needed() {
        async_io::block_on(async {
            let mut scene = Scene::new("without", networks(), true).await;
            let station = scene.until(|_| true).await;
            assert_eq!(scene.join(listed(&station, "Known"), None).await, Ok(()));
            assert_eq!(scene.join(listed(&station, "Weak"), None).await, Ok(()));
            let refused = scene.join(listed(&station, "Campus"), None).await;
            assert!(matches!(refused, Err(JoinError::Other(_))), "{refused:?}");
        });
    }

    #[test]
    fn joins_a_hidden_network() {
        async_io::block_on(async {
            let mut scene = Scene::new("hidden", networks(), true).await;
            scene.until(|_| true).await;
            let hidden = |name: &str| Target::Hidden(name.to_owned());
            assert_eq!(scene.join(hidden("Cellar"), None).await, Err(JoinError::NotFound));
            assert_eq!(scene.join(hidden("Known"), None).await, Err(JoinError::AlreadyKnown));
            assert_eq!(scene.join(hidden("Attic"), None).await, Err(JoinError::NeedsPassword));
            assert_eq!(scene.join(hidden("Attic"), Some("correct horse")).await, Ok(()));
        });
    }

    /// iwd never asks for a WPA3 password again by itself.
    #[test]
    fn a_new_password_replaces_the_saved_one() {
        async_io::block_on(async {
            let known = |name| FakeNetwork { known: true, stale: true, wpa3: true, ..FakeNetwork::new(name, "psk", -5000, "correct horse") };
            let networks = vec![known("Home"), FakeNetwork { hidden: true, ..known("Attic") }];
            let mut scene = Scene::new("changed", networks, true).await;
            let station = scene.until(|_| true).await;
            for name in ["Home", "Attic"] {
                assert_eq!(scene.join(listed(&station, name), None).await, Err(JoinError::Failed), "{name}");
                assert_eq!(scene.join(listed(&station, name), Some("correct horse")).await, Ok(()), "{name}");
                scene.until(|s| s.networks.iter().any(|n| n.name == name && n.known && n.link == Link::Online)).await;
            }
        });
    }

    #[test]
    fn stops_a_join() {
        async_io::block_on(async {
            let mut scene = Scene::new("stop", networks(), true).await;
            let station = scene.until(|_| true).await;
            scene.number += 1;
            scene.handle.send(Command::Join { number: 1, target: listed(&station, "Known"), password: None });
            let station = scene.until(|s| s.link == Link::Connecting).await;
            assert_eq!(station.networks[0].link, Link::Connecting);
            scene.handle.send(Command::Cancel);
            assert!(matches!(scene.answer().await, Err(JoinError::Other(_))));
            assert_eq!(scene.join(listed(&station, "Known"), None).await, Ok(()), "and the next one works");
        });
    }

    #[test]
    fn hears_of_what_iwd_does_by_itself() {
        async_io::block_on(async {
            let mut scene = Scene::new("itself", networks(), true).await;
            scene.until(|_| true).await;
            scene.iwd.set("connected", Some("Known")).await.unwrap();
            let station = scene.until(|s| s.link == Link::Online).await;
            assert_eq!(station.networks[0].link, Link::Online);
            scene.iwd.set("disconnected", None).await.unwrap();
            scene.until(|s| s.link == Link::Offline).await;
        });
    }

    #[test]
    fn looks_for_networks_while_somebody_is_looking() {
        async_io::block_on(async {
            let mut scene = Scene::new("look", networks(), true).await;
            scene.until(|_| true).await;
            assert_eq!(scene.iwd.scans(), 0);
            scene.handle.send(Command::Look(true));
            for _ in 0..100 {
                if scene.iwd.scans() > 0 {
                    break;
                }
                async_io::Timer::after(Duration::from_millis(20)).await;
            }
            assert_eq!(scene.iwd.scans(), 1, "once, and then not again for a while");
        });
    }

    #[test]
    fn says_when_there_is_no_adapter() {
        async_io::block_on(async {
            let mut scene = Scene::new("adapter", Vec::new(), false).await;
            let Event::State(State::Unavailable(why)) = scene.next().await else { panic!("there is none") };
            assert_eq!(why, "Sunday can't find a Wi-Fi adapter.");
        });
    }

    /// Anybody else on the bus who asks for the password gets nothing.
    #[test]
    fn only_iwd_may_ask() {
        async_io::block_on(async {
            let mut scene = Scene::new("ask", networks(), true).await;
            let station = scene.until(|_| true).await;
            let stranger = scene.bus.connect().await;
            let names: Vec<String> = {
                let answer = stranger.call_method(Some(BUS), "/", Some(BUS), "ListNames", &()).await.unwrap();
                answer.body().deserialize().unwrap()
            };
            let path = OwnedObjectPath::try_from("/net/connman/iwd/0/3/x").unwrap();
            let target = listed(&station, "Bramble");
            scene.handle.send(Command::Join { number: 1, target, password: Some(Password("correct horse".into())) });
            scene.until(|s| s.link == Link::Connecting).await;
            for name in names.iter().filter(|n| n.starts_with(':') && stranger.unique_name().unwrap().as_str() != *n) {
                let answer = stranger
                    .call_method(Some(name.as_str()), AGENT_PATH, Some("net.connman.iwd.Agent"), "RequestPassphrase", &path)
                    .await;
                assert!(answer.is_err(), "{name} told a stranger");
            }
        });
    }

    #[test]
    fn finds_a_cable() {
        let classes = temporary_directory("cable");
        let interface = |name: &str, files: &[(&str, &str)]| {
            fs::create_dir_all(classes.join(name)).unwrap();
            for (file, text) in files {
                fs::write(classes.join(name).join(file), text).unwrap();
            }
        };
        interface("lo", &[("type", "772\n"), ("carrier", "1\n")]);
        interface("wlan0", &[("type", "1\n"), ("carrier", "1\n"), ("device", ""), ("phy80211", "")]);
        interface("virtual0", &[("type", "1\n"), ("carrier", "1\n")]);
        interface("dock0", &[("type", "1\n"), ("carrier", "0\n"), ("device", "")]);
        assert!(!cable_connected(&classes));
        interface("dock0", &[("carrier", "1\n")]);
        assert!(cable_connected(&classes));
    }
}
