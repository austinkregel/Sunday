//! Pretends to be BlueZ on a private D-Bus, to see Settings › Bluetooth on a machine whose own
//! Bluetooth should be left alone (ui/README.md). Nearby are two gamepads that pair, one that
//! doesn't answer, and a keyboard, which Sunday doesn't list.
//!
//!   cargo run --features software --example fake-bluez -- <bus address> [paired]
//!
//!   paired   one gamepad is paired already

#[path = "../src/fake_bluez.rs"]
mod fake_bluez;

use std::time::Duration;

use fake_bluez::{FakeBluez, FakeDevice};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let address = arguments.next().expect("the first argument is the address of the bus");
    let paired = match arguments.next().as_deref() {
        None => false,
        Some("paired") => true,
        Some(other) => panic!("unknown option {other}"),
    };
    let pad = |name, address| FakeDevice::new(name, address, Some("input-gaming"));
    let devices = vec![
        FakeDevice { paired, trusted: paired, ..pad("Wireless Controller", "00:00:5E:00:53:01") },
        pad("Xbox Wireless Controller", "00:00:5E:00:53:02"),
        FakeDevice { answers: false, ..pad("Tired Controller", "00:00:5E:00:53:03") },
        FakeDevice::new("Keyboard", "00:00:5E:00:53:04", Some("input-keyboard")),
    ];
    async_io::block_on(async {
        let bus = zbus::connection::Builder::address(address.as_str()).build().await.expect("cannot reach the bus");
        let _fake = FakeBluez::start(&bus, devices, Duration::from_secs(2)).await.expect("cannot be BlueZ on this bus");
        println!("ready");
        bus.closed().await;
    });
}
