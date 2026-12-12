//! A stand-in for iwd, for the tests and for examples/fake-iwd.rs: the parts of its
//! D-Bus interface that wifi.rs uses, answering the way iwd 3.12 does (src/station.c,
//! src/network.c, src/agent.c).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use zbus::message::Header;
use zbus::{Connection, DBusError, OwnedObjectPath, Variant, interface};

const SERVICE: &str = "net.connman.iwd";
const STATION: &str = "net.connman.iwd.Station";
const NETWORK: &str = "net.connman.iwd.Network";
const KNOWN_NETWORK: &str = "net.connman.iwd.KnownNetwork";
const STATION_PATH: &str = "/net/connman/iwd/0/3";

#[derive(Debug, Clone)]
pub struct FakeNetwork {
    pub name: String,
    /// iwd's word for it: open, psk, 8021x or wep.
    pub kind: &'static str,
    /// Hundredths of a dBm.
    pub level: i16,
    pub password: &'static str,
    pub known: bool,
    /// The password has changed since iwd saved it.
    pub stale: bool,
    /// Uses WPA3. When a saved password fails there, iwd doesn't ask for another
    /// (station_connect_cb in src/station.c).
    pub wpa3: bool,
    /// Broadcasts no name, so it is listed only while it's known.
    pub hidden: bool,
}

impl FakeNetwork {
    pub fn new(name: &str, kind: &'static str, level: i16, password: &'static str) -> FakeNetwork {
        FakeNetwork { name: name.to_owned(), kind, level, password, known: false, stale: false, wpa3: false, hidden: false }
    }

    fn id(&self) -> String {
        let hex: String = self.name.bytes().map(|b| format!("{b:02x}")).collect();
        format!("{hex}_{}", self.kind)
    }

    fn path(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(format!("{STATION_PATH}/{}", self.id())).unwrap()
    }

    fn known_path(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(format!("/net/connman/iwd/{}", self.id())).unwrap()
    }

    fn listed(&self) -> bool {
        self.known || !self.hidden
    }
}

#[derive(Debug, DBusError)]
#[zbus(prefix = "net.connman.iwd")]
pub enum FakeError {
    #[zbus(error)]
    Bus(zbus::Error),
    Aborted(String),
    Failed(String),
    InvalidFormat(String),
    NoAgent(String),
    NotFound(String),
    NotSupported(String),
    NotConfigured(String),
    AlreadyProvisioned(String),
    NotHidden(String),
}

fn say<T>(error: fn(String) -> FakeError) -> Result<T, FakeError> {
    Err(error("as iwd would".to_owned()))
}

struct World {
    networks: Vec<FakeNetwork>,
    state: &'static str,
    current: Option<OwnedObjectPath>,
    /// Whose agent it is, and where.
    agent: Option<(String, OwnedObjectPath)>,
    /// Counts joins and disconnects: a join that isn't the latest was aborted.
    turn: u32,
    /// A join failed, so the saved password isn't trusted any more.
    ask_again: Vec<OwnedObjectPath>,
    adapter: bool,
    scans: u32,
}

#[derive(Clone)]
pub struct FakeIwd {
    bus: Connection,
    world: Arc<Mutex<World>>,
    /// How long a join takes.
    delay: Duration,
}

impl FakeIwd {
    /// Takes iwd's name on this bus.
    pub async fn start(bus: &Connection, networks: Vec<FakeNetwork>, adapter: bool, delay: Duration) -> zbus::Result<FakeIwd> {
        let world = World {
            networks,
            state: "disconnected",
            current: None,
            agent: None,
            turn: 0,
            ask_again: Vec::new(),
            adapter,
            scans: 0,
        };
        let fake = FakeIwd { bus: bus.clone(), world: Arc::new(Mutex::new(world)), delay };
        let server = bus.object_server();
        server.at("/", Objects(fake.clone())).await?;
        server.at("/net/connman/iwd", AgentManager(fake.clone())).await?;
        server.at(STATION_PATH, Station(fake.clone())).await?;
        let networks = fake.lock().networks.clone();
        for network in networks {
            server.at(network.path(), Network(fake.clone(), network.path())).await?;
            server.at(network.known_path(), KnownNetwork(fake.clone(), network.path())).await?;
        }
        bus.request_name(SERVICE).await?;
        Ok(fake)
    }

    fn lock(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }

    pub fn scans(&self) -> u32 {
        self.lock().scans
    }

    /// As when it falls out of range, or iwd joins it by itself.
    pub async fn set(&self, state: &'static str, network: Option<&str>) -> zbus::Result<()> {
        {
            let mut world = self.lock();
            world.current = network.map(|name| world.networks.iter().find(|n| n.name == name).unwrap().path());
            world.state = state;
        }
        self.changed().await
    }

    async fn changed(&self) -> zbus::Result<()> {
        let state = self.lock().state;
        let body = (STATION, HashMap::from([("State", Variant::from(state))]), Vec::<String>::new());
        self.bus
            .emit_signal(None::<&str>, STATION_PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", &body)
            .await
    }

    /// iwd asks its agent, with the network's path.
    async fn ask(&self, network: &OwnedObjectPath) -> Result<String, FakeError> {
        let Some((owner, path)) = self.lock().agent.clone() else { return say(FakeError::NoAgent) };
        let answer = self
            .bus
            .call_method(Some(owner.as_str()), &path, Some("net.connman.iwd.Agent"), "RequestPassphrase", network)
            .await;
        match answer {
            Ok(answer) => Ok(answer.body().deserialize()?),
            Err(_) => say(FakeError::Aborted),
        }
    }

    async fn join(&self, path: &OwnedObjectPath) -> Result<(), FakeError> {
        let (network, ask) = {
            let world = self.lock();
            let network = world.networks.iter().find(|n| n.path() == *path).unwrap().clone();
            let ask = !network.known || world.ask_again.contains(path);
            (network, ask)
        };
        let mut right = true;
        match network.kind {
            "open" => {}
            "psk" if ask => {
                let password = self.ask(path).await?;
                if !(8..=63).contains(&password.len()) {
                    return say(FakeError::InvalidFormat);
                }
                right = password == network.password;
            }
            "psk" => right = !network.stale,
            "8021x" => return say(FakeError::NotConfigured),
            _ => return say(FakeError::NotSupported),
        }
        let turn = {
            let mut world = self.lock();
            world.turn += 1;
            world.state = "connecting";
            world.current = Some(path.clone());
            world.turn
        };
        self.changed().await?;
        async_io::Timer::after(self.delay).await;
        if self.lock().turn != turn {
            return say(FakeError::Aborted);
        }
        {
            let mut world = self.lock();
            if right {
                world.state = "connected";
                let network = world.networks.iter_mut().find(|n| n.path() == *path).unwrap();
                (network.known, network.stale) = (true, false);
                world.ask_again.retain(|p| p != path);
            } else {
                world.state = "disconnected";
                world.current = None;
                if !network.wpa3 {
                    world.ask_again.push(path.clone());
                }
            }
        }
        self.changed().await?;
        if right { Ok(()) } else { say(FakeError::Failed) }
    }
}

struct AgentManager(FakeIwd);

#[interface(name = "net.connman.iwd.AgentManager")]
impl AgentManager {
    fn register_agent(&self, path: OwnedObjectPath, #[zbus(header)] header: Header<'_>) {
        self.0.lock().agent = Some((header.sender().unwrap().to_string(), path));
    }
}

struct Network(FakeIwd, OwnedObjectPath);

#[interface(name = "net.connman.iwd.Network")]
impl Network {
    async fn connect(&self) -> Result<(), FakeError> {
        self.0.join(&self.1).await
    }
}

struct KnownNetwork(FakeIwd, OwnedObjectPath);

#[interface(name = "net.connman.iwd.KnownNetwork")]
impl KnownNetwork {
    /// iwd answers first. It drops the network once it sees that the file is gone.
    async fn forget(&self) {
        let KnownNetwork(iwd, path) = self;
        let (iwd, path) = (iwd.clone(), path.clone());
        let later = async move {
            async_io::Timer::after(iwd.delay).await;
            iwd.lock().networks.iter_mut().find(|n| n.path() == path).unwrap().known = false;
            iwd.changed().await.unwrap();
        };
        std::thread::spawn(move || async_io::block_on(later));
    }
}

struct Station(FakeIwd);

#[interface(name = "net.connman.iwd.Station")]
impl Station {
    fn scan(&self) {
        self.0.lock().scans += 1;
    }

    async fn disconnect(&self) -> Result<(), FakeError> {
        {
            let mut world = self.0.lock();
            world.turn += 1;
            world.state = "disconnected";
            world.current = None;
        }
        Ok(self.0.changed().await?)
    }

    fn get_ordered_networks(&self) -> Vec<(OwnedObjectPath, i16)> {
        self.0.lock().networks.iter().filter(|n| n.listed()).map(|n| (n.path(), n.level)).collect()
    }

    async fn connect_hidden_network(&self, name: String) -> Result<(), FakeError> {
        let found = self.0.lock().networks.iter().find(|n| n.name == name).cloned();
        match found {
            None => {
                async_io::Timer::after(self.0.delay).await;
                say(FakeError::NotFound)
            }
            Some(n) if n.known => say(FakeError::AlreadyProvisioned),
            Some(n) if !n.hidden => say(FakeError::NotHidden),
            Some(n) => self.0.join(&n.path()).await,
        }
    }
}

type Properties = HashMap<&'static str, Variant<'static>>;

struct Objects(FakeIwd);

#[interface(name = "org.freedesktop.DBus.ObjectManager")]
impl Objects {
    fn get_managed_objects(&self) -> HashMap<OwnedObjectPath, HashMap<&'static str, Properties>> {
        let world = self.0.lock();
        if !world.adapter {
            return HashMap::new();
        }
        let mut station = Properties::from([("State", world.state.into()), ("Scanning", false.into())]);
        if let Some(current) = &world.current {
            station.insert("ConnectedNetwork", current.clone().into_inner().into());
        }
        let device = Properties::from([("Name", "wlan0".into()), ("Powered", true.into())]);
        let path = OwnedObjectPath::try_from(STATION_PATH).unwrap();
        let mut objects = HashMap::from([(path, HashMap::from([(STATION, station), ("net.connman.iwd.Device", device)]))]);
        for network in world.networks.iter().filter(|n| n.listed()) {
            let mut of = Properties::from([("Name", network.name.clone().into()), ("Type", network.kind.into())]);
            if network.known {
                let known = network.known_path();
                of.insert("KnownNetwork", known.clone().into_inner().into());
                let about = Properties::from([("Name", network.name.clone().into()), ("Hidden", network.hidden.into())]);
                objects.insert(known, HashMap::from([(KNOWN_NETWORK, about)]));
            }
            objects.insert(network.path(), HashMap::from([(NETWORK, of)]));
        }
        objects
    }
}
