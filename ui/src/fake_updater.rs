//! A stand-in for systemd and its updater, for the tests and for examples/fake-updater.rs: what
//! updates.rs reads of them.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use zbus::{Connection, interface};

const PATH: &str = "/org/freedesktop/systemd1/unit/systemd_2dsysupdate_2dupdate_2eservice";

/// What it says it does, while it runs.
type Does = Arc<Mutex<Option<String>>>;

pub struct FakeUpdater {
    bus: Connection,
    does: Does,
    run: PathBuf,
}

impl FakeUpdater {
    /// Takes systemd's name on this bus. `run` is where Home looks for how updates ended.
    pub async fn start(bus: &Connection, run: &Path) -> zbus::Result<FakeUpdater> {
        let does = Does::default();
        let server = bus.object_server();
        server.at("/org/freedesktop/systemd1", Manager).await?;
        server.at(PATH, Unit(does.clone())).await?;
        server.at(PATH, Service(does.clone())).await?;
        bus.request_name("org.freedesktop.systemd1").await?;
        Ok(FakeUpdater { bus: bus.clone(), does, run: run.to_owned() })
    }

    /// It runs, and says that it does this.
    pub async fn does(&self, what: &str) -> zbus::Result<()> {
        *self.does.lock().unwrap() = Some(what.to_owned());
        self.changed().await
    }

    /// It has ended, and this is what `sunday-update-state` writes.
    pub async fn ends(&self, state: &str) -> zbus::Result<()> {
        let to = self.run.join("sunday-update");
        fs::create_dir_all(&to).unwrap();
        fs::write(to.join("state"), state).unwrap();
        *self.does.lock().unwrap() = None;
        self.changed().await
    }

    /// Any change will do: Sunday reads everything again.
    async fn changed(&self) -> zbus::Result<()> {
        let unit = self.bus.object_server().interface::<_, Unit>(PATH).await?;
        unit.get().await.active_state_changed(unit.signal_emitter()).await
    }
}

struct Manager;

#[interface(name = "org.freedesktop.systemd1.Manager")]
impl Manager {
    fn subscribe(&self) {}
}

struct Unit(Does);

#[interface(name = "org.freedesktop.systemd1.Unit")]
impl Unit {
    #[zbus(property)]
    fn active_state(&self) -> String {
        if self.0.lock().unwrap().is_some() { "active" } else { "inactive" }.to_owned()
    }
}

struct Service(Does);

#[interface(name = "org.freedesktop.systemd1.Service")]
impl Service {
    #[zbus(property)]
    fn status_text(&self) -> String {
        self.0.lock().unwrap().clone().unwrap_or_default()
    }
}
