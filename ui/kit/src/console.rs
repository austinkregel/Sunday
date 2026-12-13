//! Which virtual console is on the screen. logind switches them, as it does for Cage when
//! a person presses Ctrl+Alt+Fn.

use zbus::Connection;

/// Shows a console.
pub fn show(console: u8) -> zbus::Result<()> {
    async_io::block_on(async {
        let bus = Connection::system().await?;
        bus.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/seat/seat0",
            Some("org.freedesktop.login1.Seat"),
            "SwitchTo",
            &u32::from(console),
        )
        .await?;
        Ok(())
    })
}
