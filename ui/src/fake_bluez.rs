//! A stand-in for BlueZ, for the tests and for examples/fake-bluez.rs: the parts of its D-Bus
//! interface that bluetooth.rs uses, answering the way BlueZ 5.87 does (src/adapter.c,
//! src/device.c, src/agent.c).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use zbus::message::Header;
use zbus::{Connection, DBusError, OwnedObjectPath, OwnedVariant, Variant, interface};

const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const ADAPTER_PATH: &str = "/org/bluez/hci0";

#[derive(Debug, Clone)]
pub struct FakeDevice {
    pub name: String,
    pub address: String,
    /// BlueZ's word for what it is, if it knows.
    pub icon: Option<&'static str>,
    pub paired: bool,
    pub connected: bool,
    pub trusted: bool,
    /// It pairs and connects when asked.
    pub answers: bool,
    /// It pairs only after a long while.
    pub slow: bool,
}

impl FakeDevice {
    pub fn new(name: &str, address: &str, icon: Option<&'static str>) -> FakeDevice {
        FakeDevice { name: name.to_owned(), address: address.to_owned(), icon, paired: false, connected: false, trusted: false, answers: true, slow: false }
    }

    fn path(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(format!("{ADAPTER_PATH}/dev_{}", self.address.replace(':', "_"))).unwrap()
    }
}

#[derive(Debug, DBusError)]
#[zbus(prefix = "org.bluez.Error")]
pub enum FakeError {
    #[zbus(error)]
    Bus(zbus::Error),
    AlreadyExists(String),
    AuthenticationCanceled(String),
    ConnectionAttemptFailed(String),
    DoesNotExist(String),
    Failed(String),
    NotReady(String),
}

fn say<T>(error: fn(String) -> FakeError) -> Result<T, FakeError> {
    Err(error("as BlueZ would".to_owned()))
}

struct World {
    devices: Vec<FakeDevice>,
    powered: bool,
    /// rfkill keeps it off.
    blocked: bool,
    discovering: bool,
    /// Whose agent it is, and where.
    agent: Option<(String, OwnedObjectPath)>,
    /// What is pairing now.
    pairing: Option<OwnedObjectPath>,
    removed: u32,
}

#[derive(Clone)]
pub struct FakeBluez {
    bus: Connection,
    world: Arc<Mutex<World>>,
    /// How long pairing and connecting take.
    delay: Duration,
}

impl FakeBluez {
    /// Takes BlueZ's name on this bus.
    pub async fn start(bus: &Connection, devices: Vec<FakeDevice>, delay: Duration) -> zbus::Result<FakeBluez> {
        let paths: Vec<_> = devices.iter().map(FakeDevice::path).collect();
        let world = World { devices, powered: false, blocked: false, discovering: false, agent: None, pairing: None, removed: 0 };
        let fake = FakeBluez { bus: bus.clone(), world: Arc::new(Mutex::new(world)), delay };
        let server = bus.object_server();
        server.at("/", Objects(fake.clone())).await?;
        server.at("/org/bluez", AgentManager(fake.clone())).await?;
        server.at(ADAPTER_PATH, Adapter(fake.clone())).await?;
        for path in paths {
            server.at(path.clone(), Device(fake.clone(), path)).await?;
        }
        bus.request_name("org.bluez").await?;
        Ok(fake)
    }

    fn lock(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }

    /// Any change will do: Sunday reads everything again.
    async fn changed(&self) -> zbus::Result<()> {
        let powered = self.lock().powered;
        let body = (ADAPTER, HashMap::from([("Powered", Variant::from(powered))]), Vec::<String>::new());
        self.bus.emit_signal(None::<&str>, ADAPTER_PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", &body).await
    }

    fn change(&self, path: &OwnedObjectPath, change: impl FnOnce(&mut FakeDevice)) {
        change(self.lock().devices.iter_mut().find(|d| d.path() == *path).unwrap());
    }

    fn device(&self, path: &OwnedObjectPath) -> FakeDevice {
        self.lock().devices.iter().find(|d| d.path() == *path).unwrap().clone()
    }

    async fn set(&self, path: &OwnedObjectPath, property: &str, value: bool) -> zbus::Result<()> {
        if path.as_str() == ADAPTER_PATH {
            assert_eq!(property, "Powered");
            let mut world = self.lock();
            if value && world.blocked {
                return Err(zbus::Error::Failure("Blocked through rfkill".to_owned()));
            }
            world.powered = value;
            world.discovering &= value;
        } else {
            assert_eq!(property, "Trusted");
            self.change(path, |d| d.trusted = value);
        }
        self.changed().await
    }
}

/// What only the tests look at.
#[cfg(test)]
impl FakeBluez {
    pub fn discovering(&self) -> bool {
        self.lock().discovering
    }

    pub fn powered(&self) -> bool {
        self.lock().powered
    }

    pub fn trusted(&self, name: &str) -> bool {
        self.lock().devices.iter().find(|d| d.name == name).unwrap().trusted
    }

    /// How often something was forgotten.
    pub fn removed(&self) -> u32 {
        self.lock().removed
    }

    pub fn block(&self) {
        self.lock().blocked = true;
    }

    pub fn slow(&self, name: &str) {
        self.lock().devices.iter_mut().find(|d| d.name == name).unwrap().slow = true;
    }

    /// The adapter went away and came back, off as always.
    pub async fn reset(&self) -> zbus::Result<()> {
        {
            let mut world = self.lock();
            (world.powered, world.discovering) = (false, false);
        }
        self.changed().await
    }

    /// Waits until something is pairing.
    pub async fn pairing(&self) {
        for _ in 0..500 {
            if self.lock().pairing.is_some() {
                return;
            }
            async_io::Timer::after(Duration::from_millis(10)).await;
        }
        panic!("nothing pairs");
    }

    pub fn agent(&self) -> String {
        self.lock().agent.clone().expect("it has registered").0
    }

    /// Whether the agent agrees.
    pub async fn asks(&self, method: &str, device: &OwnedObjectPath) -> bool {
        let (owner, path) = self.lock().agent.clone().expect("it has registered");
        self.bus.call_method(Some(owner.as_str()), &path, Some("org.bluez.Agent1"), method, device).await.is_ok()
    }
}

struct AgentManager(FakeBluez);

#[interface(name = "org.bluez.AgentManager1")]
impl AgentManager {
    fn register_agent(&self, path: OwnedObjectPath, capability: String, #[zbus(header)] header: Header<'_>) -> Result<(), FakeError> {
        assert_eq!(capability, "NoInputNoOutput");
        let mut world = self.0.lock();
        let sender = header.sender().unwrap().to_string();
        if world.agent.as_ref().is_some_and(|(owner, _)| *owner == sender) {
            return say(FakeError::AlreadyExists);
        }
        world.agent = Some((sender, path));
        Ok(())
    }
}

struct Adapter(FakeBluez);

#[interface(name = "org.bluez.Adapter1")]
impl Adapter {
    #[zbus(property)]
    fn powered(&self) -> bool {
        self.0.lock().powered
    }

    #[zbus(property)]
    async fn set_powered(&self, on: bool) -> zbus::Result<()> {
        self.0.set(&OwnedObjectPath::try_from(ADAPTER_PATH).unwrap(), "Powered", on).await
    }

    async fn start_discovery(&self) -> Result<(), FakeError> {
        {
            let mut world = self.0.lock();
            if !world.powered {
                return say(FakeError::NotReady);
            }
            world.discovering = true;
        }
        Ok(self.0.changed().await?)
    }

    async fn stop_discovery(&self) -> Result<(), FakeError> {
        {
            let mut world = self.0.lock();
            if !world.discovering {
                return say(FakeError::Failed);
            }
            world.discovering = false;
        }
        Ok(self.0.changed().await?)
    }

    async fn remove_device(&self, path: OwnedObjectPath) -> Result<(), FakeError> {
        {
            let mut world = self.0.lock();
            let Some(device) = world.devices.iter_mut().find(|d| d.path() == path) else { return say(FakeError::DoesNotExist) };
            (device.paired, device.connected, device.trusted) = (false, false, false);
            world.removed += 1;
        }
        Ok(self.0.changed().await?)
    }
}

struct Device(FakeBluez, OwnedObjectPath);

#[interface(name = "org.bluez.Device1")]
impl Device {
    #[zbus(property)]
    fn trusted(&self) -> bool {
        self.0.device(&self.1).trusted
    }

    #[zbus(property)]
    async fn set_trusted(&self, on: bool) -> zbus::Result<()> {
        self.0.set(&self.1, "Trusted", on).await
    }

    async fn pair(&self) -> Result<(), FakeError> {
        let Device(bluez, path) = self;
        let device = bluez.device(path);
        if device.paired {
            return say(FakeError::AlreadyExists);
        }
        bluez.lock().pairing = Some(path.clone());
        let waits = if device.slow { Duration::from_secs(30) } else { bluez.delay };
        let since = std::time::Instant::now();
        while since.elapsed() < waits {
            async_io::Timer::after(Duration::from_millis(5)).await;
            if bluez.lock().pairing.is_none() {
                return say(FakeError::AuthenticationCanceled);
            }
        }
        bluez.lock().pairing = None;
        if !device.answers {
            return say(FakeError::ConnectionAttemptFailed);
        }
        bluez.change(path, |d| d.paired = true);
        Ok(bluez.changed().await?)
    }

    fn cancel_pairing(&self) -> Result<(), FakeError> {
        match self.0.lock().pairing.take() {
            Some(_) => Ok(()),
            None => say(FakeError::DoesNotExist),
        }
    }

    async fn connect(&self) -> Result<(), FakeError> {
        let Device(bluez, path) = self;
        async_io::Timer::after(bluez.delay).await;
        if !bluez.device(path).answers {
            return say(FakeError::Failed);
        }
        bluez.change(path, |d| d.connected = true);
        Ok(bluez.changed().await?)
    }

    async fn disconnect(&self) -> Result<(), FakeError> {
        self.0.change(&self.1, |d| d.connected = false);
        Ok(self.0.changed().await?)
    }
}

type Properties = HashMap<&'static str, OwnedVariant>;

struct Objects(FakeBluez);

#[interface(name = "org.freedesktop.DBus.ObjectManager")]
impl Objects {
    fn get_managed_objects(&self) -> HashMap<OwnedObjectPath, HashMap<&'static str, Properties>> {
        let world = self.0.lock();
        let own = |value: Variant<'_>| OwnedVariant::try_from(value).unwrap();
        let adapter = Properties::from([("Powered", own(world.powered.into())), ("Discovering", own(world.discovering.into()))]);
        let path = OwnedObjectPath::try_from(ADAPTER_PATH).unwrap();
        let mut objects = HashMap::from([(path.clone(), HashMap::from([(ADAPTER, adapter)]))]);
        for device in world.devices.iter().filter(|d| d.paired || world.discovering) {
            let mut of = Properties::from([
                ("Adapter", own(path.clone().into_inner().into())),
                ("Address", own(device.address.clone().into())),
                ("Alias", own(device.name.clone().into())),
                ("Paired", own(device.paired.into())),
                ("Trusted", own(device.trusted.into())),
                ("Connected", own(device.connected.into())),
            ]);
            if let Some(icon) = device.icon {
                of.insert("Icon", own(icon.into()));
            }
            objects.insert(device.path(), HashMap::from([(DEVICE, of)]));
        }
        objects
    }
}
