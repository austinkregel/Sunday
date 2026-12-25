//! Pretends to be systemd's updater on a private D-Bus, to see the Updates row in Settings
//! (ui/README.md). It downloads nothing.
//!
//!   SUNDAY_RUN=/some/directory cargo run --features software --example fake-updater -- <bus address>
//!
//! Each line it is given stands for something that happens: `look` for a check that begins,
//! `load` for a download that is under way, and for how it ended `none` (nothing newer), `ready`,
//! `broken` (it didn't start) or `fail`.

#[path = "../src/fake_updater.rs"]
mod fake_updater;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use fake_updater::FakeUpdater;

fn main() {
    let address = std::env::args().nth(1).expect("the first argument is the address of the bus");
    let run = PathBuf::from(std::env::var_os("SUNDAY_RUN").expect("SUNDAY_RUN must be set"));
    async_io::block_on(async {
        let bus = zbus::connection::Builder::address(address.as_str()).build().await.expect("cannot reach the bus");
        let updater = FakeUpdater::start(&bus, &run).await.expect("cannot be systemd on this bus");
        println!("ready");
        for word in std::io::stdin().lines().map_while(Result::ok) {
            let checked = format!("checked={}\n", SystemTime::now().duration_since(UNIX_EPOCH).expect("it is after 1970").as_secs());
            let done = match word.as_str() {
                "look" => updater.does("").await,
                "load" => updater.does("Updating to 'v9.9.9' (37% complete).").await,
                "none" => updater.ends(&checked).await,
                "ready" => updater.ends(&format!("{checked}waiting=v9.9.9\n")).await,
                "broken" => updater.ends("broken=v9.9.9\n").await,
                "fail" => updater.ends(&format!("{checked}failed=HTTP request to https://example.com/SHA256SUMS failed with code 404.\n")).await,
                _ => {
                    println!("{word:?} is not one of the words at the top of this file");
                    Ok(())
                }
            };
            done.expect("the bus is there");
        }
    });
}
