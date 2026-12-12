//! Pretends to be iwd on a private D-Bus, to see the Wi-Fi screens on a machine whose
//! own network should be left alone (ui/README.md). The networks are those of the
//! design, and every password is "correct horse".
//!
//!   cargo run --features software --example fake-iwd -- <bus address> [option...]
//!
//!   many         twenty more networks
//!   known        Larkspur is known already, and joined after 3 seconds
//!   changed      Larkspur is known already and uses WPA3, but its password has changed
//!   no-adapter   there is no Wi-Fi adapter

#[path = "../src/fake_iwd.rs"]
mod fake_iwd;

use std::time::Duration;

use fake_iwd::{FakeIwd, FakeNetwork};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let address = arguments.next().expect("the first argument is the address of the bus");
    let (mut many, mut known, mut changed, mut adapter) = (false, false, false, true);
    for option in arguments {
        match option.as_str() {
            "many" => many = true,
            "known" => known = true,
            "changed" => changed = true,
            "no-adapter" => adapter = false,
            other => panic!("unknown option {other}"),
        }
    }
    const PASSWORD: &str = "correct horse";
    let mut networks = vec![
        FakeNetwork { known: known || changed, stale: changed, wpa3: changed, ..FakeNetwork::new("Larkspur", "psk", -4800, PASSWORD) },
        FakeNetwork::new("Bramble", "psk", -6300, PASSWORD),
        FakeNetwork::new("Larkspur Guest", "psk", -7100, PASSWORD),
        FakeNetwork::new("Fernway", "open", -8200, ""),
        FakeNetwork::new("Hollyhock", "psk", -6500, PASSWORD),
        FakeNetwork::new("Campus", "8021x", -7000, ""),
        FakeNetwork { hidden: true, ..FakeNetwork::new("Attic", "psk", -6000, PASSWORD) },
    ];
    if many {
        networks.extend((1..=20).map(|i| FakeNetwork::new(&format!("Neighbour {i}"), "psk", -7600 - i, PASSWORD)));
    }
    async_io::block_on(async {
        let bus = zbus::connection::Builder::address(address.as_str()).build().await.expect("cannot reach the bus");
        let fake = FakeIwd::start(&bus, networks, adapter, Duration::from_secs(2)).await.expect("cannot be iwd on this bus");
        println!("ready");
        if known {
            async_io::Timer::after(Duration::from_secs(3)).await;
            fake.set("connecting", Some("Larkspur")).await.unwrap();
            async_io::Timer::after(Duration::from_secs(1)).await;
            fake.set("connected", Some("Larkspur")).await.unwrap();
        }
        println!("looked for networks {} times so far", fake.scans());
        bus.closed().await;
    });
}
