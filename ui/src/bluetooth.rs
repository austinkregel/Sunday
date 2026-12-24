//! The thread that knows about Bluetooth. It watches BlueZ over D-Bus, turns the adapter on or
//! off, and pairs gamepads (docs/decisions.md D43, D45). It reports with `Event`s and takes
//! `Command`s.
//!
//! BlueZ keeps what is paired (in /var/lib/bluetooth), and a paired gamepad connects by itself
//! when somebody presses its button. Whether Bluetooth is on is Home's to keep: BlueZ forgets it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;

use iced::futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded};
use iced::futures::future::{BoxFuture, join};
use iced::futures::stream::FuturesUnordered;
use iced::futures::{FutureExt, Stream, StreamExt, select_biased, stream};
use serde::Serialize;
use zbus::message::{Header, Type};
use zbus::names::OwnedUniqueName;
use zbus::wire::DynamicType;
use zbus::{Connection, DBusError, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant, Variant, interface};

use crate::threads::AbortOnPanic;

const SERVICE: &str = "org.bluez";
const AGENT_MANAGER: &str = "org.bluez.AgentManager1";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const BUS: &str = "org.freedesktop.DBus";

/// Where BlueZ finds the part of this program that says who may pair.
const AGENT_PATH: &str = "/sunday/bluetooth";
/// Gamepads have no code to compare or to type.
const CAPABILITY: &str = "NoInputNoOutput";
/// BlueZ's word for a gamepad or joystick (src/dbus-common.c).
const GAMEPAD: &str = "input-gaming";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Bluetooth can't be used; the sentence says why.
    Unavailable(String),
    Here(Adapter),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Adapter {
    pub on: bool,
    /// Why it isn't on, or doesn't look for gamepads, although it should.
    pub problem: Option<String>,
    /// Everything that is paired, so that everything can be forgotten.
    pub paired: Vec<Pad>,
    /// Gamepads in pairing mode nearby.
    pub found: Vec<Pad>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pad {
    /// BlueZ's object path, which has the address in it.
    pub id: String,
    pub name: String,
    pub address: String,
    pub connected: bool,
}

/// What can be done with one gamepad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Pair, and connect.
    Pair,
    Connect,
    Disconnect,
    Forget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Whether Bluetooth should be on. Until told, the adapter is left alone.
    Power(bool),
    /// The person is looking for a gamepad to add, or has stopped.
    Look(bool),
    Do(Act, String),
    /// Stop pairing this one.
    Cancel(String),
}

#[derive(Debug, Clone)]
pub enum Event {
    Ready(Handle),
    State(State),
    Done { act: Act, id: String, result: Result<(), Trouble> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// It didn't answer, or gave up.
    NoAnswer,
    /// It is paired now, but it didn't connect.
    NotConnected,
    Other(String),
}

#[derive(Debug, Clone)]
pub struct Handle(UnboundedSender<Command>);

impl Handle {
    pub fn send(&self, command: Command) {
        self.0.unbounded_send(command).expect("the Bluetooth thread runs as long as the program");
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
        .name("bluetooth".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            async_io::block_on(async {
                let bus = Connection::system().await.unwrap_or_else(|e| panic!("cannot reach the system D-Bus: {e}"));
                watch(bus, events).await.unwrap_or_else(|e| panic!("cannot watch Bluetooth over D-Bus: {e}"));
            })
        })
        .expect("cannot start the Bluetooth thread");
    stream
}

/// Runs until the bus goes away, which is an error.
async fn watch(bus: Connection, events: UnboundedSender<Event>) -> zbus::Result<()> {
    let from_bluez = MatchRule::builder().msg_type(Type::Signal).sender(SERVICE).build()?;
    let bluez_itself = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(BUS)
        .interface(BUS)
        .member("NameOwnerChanged")
        .add_arg(SERVICE)
        .build()?;
    let mut signals = stream::select(
        MessageStream::for_match_rule(from_bluez, &bus, None).await?,
        MessageStream::for_match_rule(bluez_itself, &bus, None).await?,
    );

    let chosen = Chosen::default();
    bus.object_server().at(AGENT_PATH, Agent(chosen.clone())).await?;

    let (sender, commands) = unbounded();
    let _ = events.unbounded_send(Event::Ready(Handle(sender)));
    let watcher = Watcher { bus, events, chosen, registered: None, adapter: None, wanted: None, failed: None, looking: false, searching: None };

    // As for Wi-Fi: one half only empties the queue of signals.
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

/// A call to BlueZ that took its time.
type Calls = FuturesUnordered<BoxFuture<'static, (Act, String, Result<(), Trouble>)>>;

struct Watcher {
    bus: Connection,
    events: UnboundedSender<Event>,
    chosen: Chosen,
    /// The BlueZ that knows our agent.
    registered: Option<OwnedUniqueName>,
    /// The adapter's object path.
    adapter: Option<OwnedObjectPath>,
    wanted: Option<bool>,
    /// What didn't work, and why. It isn't tried again until something else is asked for: each
    /// failure is a signal, which would bring us back at once.
    failed: Option<(What, String)>,
    looking: bool,
    /// The adapter that looks for gamepads for us.
    searching: Option<OwnedObjectPath>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Power(bool),
    Look,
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
        // Said after the state it led to.
        let mut done = None;
        loop {
            let state = self.read().await.unwrap_or_else(|e| {
                log::error!("asking BlueZ: {e}");
                (self.registered, self.adapter, self.searching) = (None, None, None);
                State::Unavailable(format!("The Bluetooth service didn't answer: {e}"))
            });
            if told.as_ref() != Some(&state) {
                self.tell(Event::State(state.clone()));
                told = Some(state);
            }
            if let Some(done) = done.take() {
                self.tell(done);
            }
            select_biased! {
                (act, id, result) = calls.select_next_some() => {
                    if act == Act::Pair {
                        self.chosen.choose(None);
                    }
                    done = Some(Event::Done { act, id, result });
                }
                command = commands.select_next_some() => self.obey(command, &calls).await,
                change = changes.next() => if change.is_none() { return },
            }
        }
    }

    async fn obey(&mut self, command: Command, calls: &Calls) {
        match command {
            Command::Power(on) => {
                self.wanted = Some(on);
                self.failed = None;
            }
            Command::Look(looking) => {
                self.looking = looking;
                self.failed = self.failed.take().filter(|(what, _)| *what != What::Look);
            }
            Command::Do(act, id) => {
                let Some(adapter) = self.adapter.clone() else {
                    return self.tell(Event::Done { act, id, result: Err(Trouble::Other("Bluetooth went away".to_owned())) });
                };
                if act == Act::Pair {
                    self.chosen.choose(Some(id.clone()));
                }
                let bus = self.bus.clone();
                calls.push(
                    async move {
                        let result = act_on(&bus, &adapter, act, &id).await;
                        if let Err(why) = &result {
                            log::warn!("{act:?} {id}: {why:?}");
                        }
                        (act, id, result)
                    }
                    .boxed(),
                );
            }
            Command::Cancel(id) => {
                // What it still asks for is refused.
                self.chosen.choose(None);
                match call(&self.bus, &id, DEVICE, "CancelPairing", &()).await {
                    Ok(_) => {}
                    // It was done already.
                    Err(e) if error_name(&e) == Some("org.bluez.Error.DoesNotExist") => {}
                    Err(e) => log::warn!("stopping the pairing: {e}"),
                }
            }
        }
    }

    /// Everything the screen needs, read afresh, once the adapter is as it should be.
    async fn read(&mut self) -> zbus::Result<State> {
        const NO_ADAPTER: &str = "Sunday can't find a Bluetooth adapter.";
        let owner = call(&self.bus, "/org/freedesktop/DBus", BUS, "GetNameOwner", &SERVICE).await;
        let owner: OwnedUniqueName = match owner {
            Ok(answer) => answer.body().deserialize()?,
            // systemd starts BlueZ when there is an adapter.
            Err(zbus::Error::FDO(e)) if matches!(*e, zbus::fdo::Error::NameHasNoOwner(_)) => {
                (self.registered, self.adapter, self.searching) = (None, None, None);
                return Ok(State::Unavailable(NO_ADAPTER.to_owned()));
            }
            Err(e) => return Err(e),
        };
        if self.registered.as_ref() != Some(&owner) {
            self.searching = None;
            self.chosen.trust(owner.clone());
            let agent = (OwnedObjectPath::try_from(AGENT_PATH)?, CAPABILITY);
            match call(&self.bus, "/org/bluez", AGENT_MANAGER, "RegisterAgent", &agent).await {
                Ok(_) => {}
                Err(e) if error_name(&e) == Some("org.bluez.Error.AlreadyExists") => {}
                Err(e) => return Err(e),
            }
            self.registered = Some(owner);
        }

        let mut objects = objects(&self.bus).await?;
        let path = objects.iter().filter(|(_, of)| of.contains_key(ADAPTER)).map(|(path, _)| path.clone()).min_by(|a, b| a.as_str().cmp(b.as_str()));
        if self.adapter != path {
            (self.adapter, self.failed) = (path.clone(), None);
        }
        let Some(path) = path else {
            self.searching = None;
            return Ok(State::Unavailable(NO_ADAPTER.to_owned()));
        };
        let mut on = flag(&objects[&path][ADAPTER], "Powered")?;
        if let Some(wanted) = self.wanted
            && wanted != on
            && !matches!(self.failed, Some((What::Power(_), _)))
        {
            match call(&self.bus, &path, PROPERTIES, "Set", &(ADAPTER, "Powered", Variant::from(wanted))).await {
                Ok(_) => {
                    on = wanted;
                    // What was found goes when it is turned off.
                    objects = self::objects(&self.bus).await?;
                }
                Err(e) => self.fail(What::Power(wanted), &e),
            }
        }
        if !on {
            // That ends a search too.
            self.searching = None;
        }
        self.search(&path, on).await;

        let (mut paired, mut found) = (Vec::new(), Vec::new());
        for (id, of) in &objects {
            let Some(device) = of.get(DEVICE) else { continue };
            let of_adapter: OwnedObjectPath = property(device, "Adapter")?.clone().try_into()?;
            if of_adapter != path {
                continue;
            }
            let pad = Pad {
                id: id.to_string(),
                name: text(device, "Alias")?.to_owned(),
                address: text(device, "Address")?.to_owned(),
                connected: flag(device, "Connected")?,
            };
            if flag(device, "Paired")? {
                paired.push(pad);
            } else if device.contains_key("Icon") && text(device, "Icon")? == GAMEPAD {
                found.push(pad);
            }
        }
        for pads in [&mut paired, &mut found] {
            pads.sort_by_cached_key(|pad| (pad.name.to_lowercase(), pad.address.clone()));
        }
        Ok(State::Here(Adapter { on, problem: self.failed.as_ref().map(|(_, why)| why.clone()), paired, found }))
    }

    /// Looks for gamepads while the person does. BlueZ goes on until it is told to stop.
    async fn search(&mut self, adapter: &OwnedObjectPath, on: bool) {
        let search = self.looking && on;
        if search == self.searching.is_some() || (search && self.failed.is_some()) {
            return;
        }
        let method = if search { "StartDiscovery" } else { "StopDiscovery" };
        match call(&self.bus, adapter, ADAPTER, method, &()).await {
            Ok(_) => self.searching = search.then(|| adapter.clone()),
            Err(e) if search => self.fail(What::Look, &e),
            Err(e) => {
                log::warn!("ending the search: {e}");
                self.searching = None;
            }
        }
    }

    fn fail(&mut self, what: What, error: &zbus::Error) {
        let doing = match what {
            What::Power(true) => "turn Bluetooth on",
            What::Power(false) => "turn Bluetooth off",
            What::Look => "look for gamepads",
        };
        log::error!("cannot {doing}: {error}");
        self.failed = Some((what, format!("Sunday can't {doing}: {error}.")));
    }
}

async fn act_on(bus: &Connection, adapter: &OwnedObjectPath, act: Act, id: &str) -> Result<(), Trouble> {
    let forget = async || {
        let path = OwnedObjectPath::try_from(id.to_owned())?;
        call(bus, adapter, ADAPTER, "RemoveDevice", &path).await
    };
    match act {
        Act::Pair => {
            // Trusted, it may connect by itself from now on.
            let paired = async {
                call(bus, id, DEVICE, "Pair", &()).await?;
                call(bus, id, PROPERTIES, "Set", &(DEVICE, "Trusted", Variant::from(true))).await
            };
            if let Err(e) = paired.await {
                // Nothing half paired stays. If it is still in pairing mode, it is found again.
                if let Err(e) = forget().await {
                    log::warn!("forgetting {id}, which didn't pair: {e}");
                }
                return Err(trouble(&e));
            }
            connect(bus, id).await.map_err(|e| {
                log::warn!("connecting {id}, which has just paired: {e}");
                Trouble::NotConnected
            })
        }
        Act::Connect => connect(bus, id).await.map_err(|e| trouble(&e)),
        Act::Disconnect => call(bus, id, DEVICE, "Disconnect", &()).await.map(|_| ()).map_err(|e| trouble(&e)),
        Act::Forget => forget().await.map(|_| ()).map_err(|e| trouble(&e)),
    }
}

async fn connect(bus: &Connection, id: &str) -> zbus::Result<()> {
    match call(bus, id, DEVICE, "Connect", &()).await {
        Ok(_) => Ok(()),
        // The gamepad was faster.
        Err(e) if matches!(error_name(&e), Some("org.bluez.Error.AlreadyConnected" | "org.bluez.Error.InProgress")) => Ok(()),
        Err(e) => Err(e),
    }
}

fn trouble(error: &zbus::Error) -> Trouble {
    match error_name(error).and_then(|name| name.strip_prefix("org.bluez.Error.")) {
        Some("ConnectionAttemptFailed" | "AuthenticationFailed" | "AuthenticationCanceled" | "AuthenticationRejected" | "AuthenticationTimeout") => Trouble::NoAnswer,
        // For Connect, BlueZ has one answer for everything.
        Some("Failed") => Trouble::NoAnswer,
        _ => Trouble::Other(error.to_string()),
    }
}

type Properties = HashMap<String, OwnedVariant>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Properties>>;

async fn objects(bus: &Connection) -> zbus::Result<Objects> {
    call(bus, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &()).await?.body().deserialize()
}

/// Calls the owner of the interface: the bus itself, or BlueZ.
async fn call<B>(bus: &Connection, path: &str, interface: &str, method: &str, body: &B) -> zbus::Result<Message>
where
    B: Serialize + DynamicType,
{
    let service = if interface == BUS { BUS } else { SERVICE };
    bus.call_method(Some(service), path, Some(interface), method, body).await
}

fn property<'a>(of: &'a Properties, name: &str) -> zbus::Result<&'a OwnedVariant> {
    of.get(name).ok_or_else(|| zbus::Error::Failure(format!("BlueZ left out {name}")))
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

/// The gamepad that somebody at this screen has chosen to pair. Nothing else may.
#[derive(Clone, Default)]
struct Chosen(Arc<Mutex<Asked>>);

#[derive(Default)]
struct Asked {
    /// The only one who may ask.
    bluez: Option<OwnedUniqueName>,
    id: Option<String>,
}

impl Chosen {
    fn lock(&self) -> std::sync::MutexGuard<'_, Asked> {
        self.0.lock().expect("nothing panics while holding this")
    }

    fn trust(&self, bluez: OwnedUniqueName) {
        self.lock().bluez = Some(bluez);
    }

    fn choose(&self, id: Option<String>) {
        self.lock().id = id;
    }

    fn allows(&self, id: &OwnedObjectPath, header: &Header<'_>) -> Result<(), AgentError> {
        let asked = self.lock();
        let by_bluez = asked.bluez.is_some() && header.sender().map(|s| s.as_str()) == asked.bluez.as_ref().map(|s| s.as_str());
        if by_bluez && asked.id.as_deref() == Some(id.as_str()) {
            return Ok(());
        }
        log::warn!("{} asked to pair or connect, and nobody here chose it", id.as_str());
        Err(AgentError::Rejected("nobody chose it".to_owned()))
    }
}

#[derive(Debug, DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum AgentError {
    #[zbus(error)]
    Bus(zbus::Error),
    Rejected(String),
}

/// What needs a code (RequestPinCode and the like) isn't here, so BlueZ can't pair it.
struct Agent(Chosen);

#[interface(name = "org.bluez.Agent1")]
impl Agent {
    fn request_authorization(&self, device: OwnedObjectPath, #[zbus(header)] header: Header<'_>) -> Result<(), AgentError> {
        self.0.allows(&device, &header)
    }

    fn authorize_service(&self, device: OwnedObjectPath, _uuid: String, #[zbus(header)] header: Header<'_>) -> Result<(), AgentError> {
        self.0.allows(&device, &header)
    }

    fn cancel(&self) {
        log::info!("BlueZ no longer needs an answer");
    }

    fn release(&self) {
        log::info!("BlueZ is stopping");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use crate::fake_bluez::{FakeBluez, FakeDevice};
    use crate::testing::Bus;

    struct Scene {
        bus: Bus,
        bluez: FakeBluez,
        /// Dropping it would end BlueZ.
        _theirs: Connection,
        events: UnboundedReceiver<Event>,
        handle: Handle,
    }

    async fn soon(events: &mut UnboundedReceiver<Event>) -> Event {
        let late = async {
            async_io::Timer::after(Duration::from_secs(10)).await;
            panic!("nothing was heard for 10 seconds");
        };
        iced::futures::future::select(events.next(), Box::pin(late)).await.factor_first().0.expect("the thread goes on")
    }

    impl Scene {
        /// BlueZ comes up later than the screen, as when udev finds the adapter.
        async fn new(name: &str, devices: Vec<FakeDevice>) -> Scene {
            let bus = Bus::start(name);
            let ours = bus.connect().await;
            let (sender, mut events) = unbounded();
            thread::spawn(move || async_io::block_on(watch(ours, sender)));
            let Event::Ready(handle) = soon(&mut events).await else { panic!("not ready") };
            let Event::State(State::Unavailable(why)) = soon(&mut events).await else { panic!("there is no BlueZ yet") };
            assert_eq!(why, "Sunday can't find a Bluetooth adapter.");
            let theirs = bus.connect().await;
            let bluez = FakeBluez::start(&theirs, devices, Duration::from_millis(20)).await.unwrap();
            Scene { bus, bluez, _theirs: theirs, events, handle }
        }

        async fn until(&mut self, like: impl Fn(&Adapter) -> bool) -> Adapter {
            loop {
                if let Event::State(State::Here(adapter)) = soon(&mut self.events).await
                    && like(&adapter)
                {
                    return adapter;
                }
            }
        }

        async fn done(&mut self) -> (Act, Result<(), Trouble>) {
            loop {
                if let Event::Done { act, result, .. } = soon(&mut self.events).await {
                    return (act, result);
                }
            }
        }

        /// Turned on, with what is found nearby.
        async fn looking(&mut self, found: usize) -> Adapter {
            self.handle.send(Command::Power(true));
            self.handle.send(Command::Look(true));
            self.until(|a| a.on && a.found.len() == found).await
        }
    }

    fn devices() -> Vec<FakeDevice> {
        vec![
            FakeDevice::new("Wireless Controller", "00:00:5E:00:53:01", Some(GAMEPAD)),
            FakeDevice::new("Keyboard", "00:00:5E:00:53:02", Some("input-keyboard")),
            FakeDevice::new("00-00-5E-00-53-03", "00:00:5E:00:53:03", None),
        ]
    }

    #[test]
    fn stays_off_until_told() {
        async_io::block_on(async {
            let mut scene = Scene::new("bt-off", devices()).await;
            let adapter = scene.until(|_| true).await;
            assert_eq!(adapter, Adapter::default());
            scene.handle.send(Command::Power(true));
            assert!(scene.until(|a| a.on).await.found.is_empty(), "nobody looks");
            assert!(!scene.bluez.discovering());
            scene.handle.send(Command::Power(false));
            scene.until(|a| !a.on).await;
        });
    }

    #[test]
    fn finds_gamepads_only_and_only_while_somebody_looks() {
        async_io::block_on(async {
            let mut scene = Scene::new("bt-find", devices()).await;
            let adapter = scene.looking(1).await;
            assert_eq!((adapter.found[0].name.as_str(), adapter.found[0].address.as_str()), ("Wireless Controller", "00:00:5E:00:53:01"));
            assert!(scene.bluez.discovering());
            scene.handle.send(Command::Look(false));
            scene.until(|a| a.found.is_empty()).await;
            assert!(!scene.bluez.discovering());
        });
    }

    #[test]
    fn pairs_trusts_and_connects() {
        async_io::block_on(async {
            let mut scene = Scene::new("bt-pair", devices()).await;
            let id = scene.looking(1).await.found[0].id.clone();
            scene.handle.send(Command::Do(Act::Pair, id.clone()));
            let mut paired = None;
            let result = loop {
                match soon(&mut scene.events).await {
                    Event::State(State::Here(adapter)) => paired = Some(adapter),
                    Event::Done { act: Act::Pair, result, .. } => break result,
                    _ => {}
                }
            };
            assert_eq!(result, Ok(()));
            if !paired.is_some_and(|a| a.paired.len() == 1 && a.paired[0].connected && a.found.is_empty()) {
                scene.until(|a| a.paired.len() == 1 && a.paired[0].connected && a.found.is_empty()).await;
            }
            assert!(scene.bluez.trusted("Wireless Controller"), "so that it may connect by itself");

            scene.handle.send(Command::Do(Act::Disconnect, id.clone()));
            scene.until(|a| a.paired.iter().all(|p| !p.connected)).await;
            assert_eq!(scene.done().await, (Act::Disconnect, Ok(())));
            scene.handle.send(Command::Do(Act::Forget, id));
            scene.until(|a| a.paired.is_empty()).await;
        });
    }

    #[test]
    fn one_that_does_not_answer_leaves_nothing_behind() {
        async_io::block_on(async {
            let deaf = FakeDevice { answers: false, ..devices().remove(0) };
            let mut scene = Scene::new("bt-deaf", vec![deaf]).await;
            let id = scene.looking(1).await.found[0].id.clone();
            scene.handle.send(Command::Do(Act::Pair, id));
            assert_eq!(scene.done().await, (Act::Pair, Err(Trouble::NoAnswer)));
            assert_eq!(scene.bluez.removed(), 1);
        });
    }

    #[test]
    fn a_pairing_can_be_stopped() {
        async_io::block_on(async {
            let slow = FakeDevice { slow: true, ..devices().remove(0) };
            let mut scene = Scene::new("bt-stop", vec![slow]).await;
            let id = scene.looking(1).await.found[0].id.clone();
            scene.handle.send(Command::Do(Act::Pair, id.clone()));
            scene.bluez.pairing().await;
            scene.handle.send(Command::Cancel(id));
            assert_eq!(scene.done().await, (Act::Pair, Err(Trouble::NoAnswer)));
        });
    }

    #[test]
    fn turns_a_new_adapter_on_again() {
        async_io::block_on(async {
            let mut scene = Scene::new("bt-again", Vec::new()).await;
            scene.handle.send(Command::Power(true));
            scene.until(|a| a.on).await;
            // As after sleep, when the adapter comes back.
            scene.bluez.reset().await.unwrap();
            for _ in 0..500 {
                if scene.bluez.powered() {
                    return;
                }
                async_io::Timer::after(Duration::from_millis(10)).await;
            }
            panic!("it stayed off");
        });
    }

    #[test]
    fn says_why_it_cannot_be_turned_on() {
        async_io::block_on(async {
            let mut scene = Scene::new("bt-blocked", Vec::new()).await;
            scene.until(|_| true).await;
            scene.bluez.block();
            scene.handle.send(Command::Power(true));
            let adapter = scene.until(|a| a.problem.is_some()).await;
            assert!(!adapter.on);
            assert!(adapter.problem.unwrap().starts_with("Sunday can't turn Bluetooth on: "));
        });
    }

    #[test]
    fn nothing_pairs_that_nobody_chose() {
        async_io::block_on(async {
            let mut scene = Scene::new("bt-agent", devices()).await;
            let id = scene.looking(1).await.found[0].id.clone();
            let path = OwnedObjectPath::try_from(id.clone()).unwrap();
            assert!(!scene.bluez.asks("RequestAuthorization", &path).await, "nobody chose it");
            // Somebody else on the bus asks while a pairing goes on.
            scene.bluez.slow("Wireless Controller");
            scene.handle.send(Command::Do(Act::Pair, id));
            scene.bluez.pairing().await;
            assert!(scene.bluez.asks("RequestAuthorization", &path).await);
            let other = OwnedObjectPath::try_from("/org/bluez/hci0/dev_00_00_5E_00_53_02").unwrap();
            assert!(!scene.bluez.asks("RequestAuthorization", &other).await, "it isn't the one");
            let stranger = scene.bus.connect().await;
            let agent = scene.bluez.agent();
            let answer = stranger.call_method(Some(agent.as_str()), AGENT_PATH, Some("org.bluez.Agent1"), "RequestAuthorization", &path).await;
            assert!(answer.is_err(), "only BlueZ may ask");
        });
    }
}
