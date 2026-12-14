//! Sleep, restart and switching off, all by logind. Before each sleep, whoever asked for it,
//! logind waits for the guard, which locks the device first.

use std::sync::mpsc::Sender;

use futures_lite::StreamExt;
use zbus::{Connection, OwnedFd, proxy};

use crate::watch::Heard;

#[proxy(interface = "org.freedesktop.login1.Manager", default_service = "org.freedesktop.login1", default_path = "/org/freedesktop/login1")]
trait Manager {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;
    fn suspend(&self, interactive: bool) -> zbus::Result<()>;
    fn reboot(&self, interactive: bool) -> zbus::Result<()>;
    fn power_off(&self, interactive: bool) -> zbus::Result<()>;
    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
}

pub struct Power {
    logind: ManagerProxy<'static>,
    /// Sleep waits as long as this is open.
    held: Option<OwnedFd>,
}

impl Power {
    pub fn connect() -> zbus::Result<Power> {
        let logind = async_io::block_on(async { ManagerProxy::new(&Connection::system().await?).await })?;
        let mut power = Power { logind, held: None };
        power.hold_sleep()?;
        Ok(power)
    }

    pub fn hold_sleep(&mut self) -> zbus::Result<()> {
        self.held = Some(async_io::block_on(self.logind.inhibit("sleep", "Sunday", "Locks the device first", "delay"))?);
        Ok(())
    }

    pub fn let_sleep(&mut self) {
        self.held = None;
    }

    pub fn sleep(&self) -> zbus::Result<()> {
        async_io::block_on(self.logind.suspend(false))
    }

    pub fn restart(&self) -> zbus::Result<()> {
        async_io::block_on(self.logind.reboot(false))
    }

    pub fn power_off(&self) -> zbus::Result<()> {
        async_io::block_on(self.logind.power_off(false))
    }

    /// Says when the device is about to sleep, and when it is awake. The work that is returned
    /// ends only with an error.
    pub fn listen(&self) -> zbus::Result<impl FnOnce(&Sender<Heard>) -> zbus::Result<()> + Send + 'static> {
        let mut signals = async_io::block_on(self.logind.receive_prepare_for_sleep())?;
        Ok(move |heard: &Sender<Heard>| {
            async_io::block_on(async {
                while let Some(signal) = signals.next().await {
                    heard.send(Heard::Sleeping(*signal.args()?.start())).expect("the guard listens as long as it runs");
                }
                Err(zbus::Error::Failure("the connection to logind ended".to_owned()))
            })
        })
    }
}
