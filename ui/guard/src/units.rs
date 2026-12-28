//! Units that systemd runs for the guard, such as the powerwash request, the diagnostics report and
//! the updater. They need more than the guard may do itself (D30), so systemd runs them, as root with no limits.

use futures_lite::StreamExt;
use zbus::proxy::CacheProperties;
use zbus::{Connection, ObjectPath, OwnedObjectPath, proxy};

#[proxy(interface = "org.freedesktop.systemd1.Manager", default_service = "org.freedesktop.systemd1", default_path = "/org/freedesktop/systemd1")]
trait Manager {
    /// Without it, systemd says nothing about jobs.
    fn subscribe(&self) -> zbus::Result<()>;
    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    fn get_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
    /// The same, and loads it if systemd has forgotten it.
    fn load_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
    /// Keeps it loaded while this connection is open, also once it has ended.
    fn ref_unit(&self, name: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn job_removed(&self, id: u32, job: ObjectPath<'_>, unit: String, result: String) -> zbus::Result<()>;
}

#[proxy(interface = "org.freedesktop.systemd1.Unit", default_service = "org.freedesktop.systemd1")]
trait Unit {
    /// Whether its conditions were met the last time it was started. A unit whose conditions
    /// aren't met doesn't run, and its job is still done.
    #[zbus(property)]
    fn condition_result(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn active_state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn sub_state(&self) -> zbus::Result<String>;
}

/// Starts the unit and waits until systemd is done with it. It worked only if it ran and ended
/// well.
pub fn run(unit: &str) -> Result<(), String> {
    run_on(async_io::block_on(Connection::system()).map_err(|e| e.to_string())?, unit)
}

/// The same with any systemd, such as a person's own.
pub fn run_on(bus: Connection, unit: &str) -> Result<(), String> {
    async_io::block_on(started(&bus, unit)).map_err(|e| e.to_string())?
}

/// The first of the units that is running now, whoever started it.
pub fn running(units: &[&'static str]) -> Result<Option<&'static str>, String> {
    running_on(async_io::block_on(Connection::system()).map_err(|e| e.to_string())?, units)
}

/// The same with any systemd.
pub fn running_on(bus: Connection, units: &[&'static str]) -> Result<Option<&'static str>, String> {
    async_io::block_on(async {
        let systemd = ManagerProxy::new(&bus).await?;
        for &unit in units {
            let path = systemd.load_unit(unit).await?;
            let state = UnitProxy::builder(&bus).path(path).cache_properties(CacheProperties::No).build().await?;
            if runs(&state.active_state().await?, &state.sub_state().await?) {
                return Ok(Some(unit));
            }
        }
        Ok(None)
    })
    .map_err(|e: zbus::Error| format!("systemd doesn't say what runs: {e}"))
}

/// Whether a unit in these states is at work. Everything counts but the states in which surely
/// nothing of it runs: ended, and a one-shot that stays "active" after it has ended.
fn runs(active: &str, sub: &str) -> bool {
    !matches!((active, sub), ("inactive" | "failed", _) | ("active", "exited"))
}

async fn started(bus: &Connection, unit: &str) -> zbus::Result<Result<(), String>> {
    let systemd = ManagerProxy::new(bus).await?;
    // Before it starts, so that its end can't come first.
    let mut ended = systemd.receive_job_removed().await?;
    systemd.subscribe().await?;
    // Otherwise systemd forgets a unit that has run and ended, and what it says of it with it.
    systemd.ref_unit(unit).await?;
    let job = systemd.start_unit(unit, "replace").await?;
    let result = loop {
        let signal = ended.next().await.ok_or_else(|| zbus::Error::Failure("the connection to systemd ended".to_owned()))?;
        let args = signal.args()?;
        if args.job().as_str() == job.as_str() {
            break args.result().clone();
        }
    };
    if result != "done" {
        return Ok(Err(format!("{unit} ended with \"{result}\"")));
    }
    let path = systemd.get_unit(unit).await?;
    let ran = UnitProxy::builder(bus).path(path).cache_properties(CacheProperties::No).build().await?.condition_result().await?;
    Ok(if ran { Ok(()) } else { Err(format!("{unit} didn't run, because its conditions aren't met")) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_runs() {
        // The updater: before its check, during it, and after it, while its state is written.
        for (active, sub) in [("activating", "start-pre"), ("active", "running"), ("deactivating", "stop-post"), ("activating", "start"), ("reloading", "reload")] {
            assert!(runs(active, sub), "{active} {sub}");
        }
        for (active, sub) in [("inactive", "dead"), ("failed", "failed"), ("active", "exited")] {
            assert!(!runs(active, sub), "{active} {sub}");
        }
    }
}
