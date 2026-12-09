//! The system battery, read from sysfs.
//!
//! Attribute meanings are the kernel's (Documentation/ABI/testing/sysfs-class-power).
//! The design's top bar shows the battery item only when a system battery exists, so
//! "no battery" is a normal result. Anything the design has no state for (a second
//! system battery, an unreadable attribute, a status value outside the four handled)
//! stops the program with a message naming the file and the value.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const POWER_SUPPLY: &str = "/sys/class/power_supply";

/// One system battery: its sysfs directory.
#[derive(Debug, Clone)]
pub struct Battery {
    dir: PathBuf,
}

/// What `status` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charge {
    Charging,
    Discharging,
    /// On the charger but not taking charge (for example held below full by a charge limit).
    NotCharging,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// 0 to 100, from `capacity`.
    pub percent: u8,
    pub charge: Charge,
}

fn read_attr(path: &Path) -> String {
    match fs::read_to_string(path) {
        Ok(s) => s.trim_end_matches('\n').to_owned(),
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    }
}

/// Reads an attribute that the kernel creates only for some supplies.
fn read_optional_attr(path: &Path) -> Option<String> {
    match fs::read_to_string(path) {
        Ok(s) => Some(s.trim_end_matches('\n').to_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    }
}

impl Battery {
    /// Finds the system battery. Supplies whose `scope` is `Device` (a mouse,
    /// a keyboard) power something else and are not counted.
    pub fn find() -> Option<Battery> {
        Battery::find_in(Path::new(POWER_SUPPLY))
    }

    fn find_in(root: &Path) -> Option<Battery> {
        let entries = match fs::read_dir(root) {
            Ok(e) => e,
            Err(e) => panic!("cannot list {}: {e}", root.display()),
        };
        let mut found: Vec<PathBuf> = Vec::new();
        for entry in entries {
            let dir = match entry {
                Ok(e) => e.path(),
                Err(e) => panic!("cannot list {}: {e}", root.display()),
            };
            if read_attr(&dir.join("type")) != "Battery" {
                continue;
            }
            if read_optional_attr(&dir.join("scope")).as_deref() == Some("Device") {
                continue;
            }
            found.push(dir);
        }
        match found.len() {
            0 => None,
            1 => Some(Battery { dir: found.remove(0) }),
            _ => panic!(
                "more than one system battery, and the design shows one: {}",
                found.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", ")
            ),
        }
    }

    pub fn read(&self) -> Reading {
        let capacity_path = self.dir.join("capacity");
        let capacity = read_attr(&capacity_path);
        let percent: u8 = match capacity.parse() {
            Ok(p) if p <= 100 => p,
            _ => panic!("{} holds {capacity:?}, not a percentage", capacity_path.display()),
        };
        let status_path = self.dir.join("status");
        let charge = match read_attr(&status_path).as_str() {
            "Charging" => Charge::Charging,
            "Discharging" => Charge::Discharging,
            "Not charging" => Charge::NotCharging,
            "Full" => Charge::Full,
            other => panic!(
                "{} holds {other:?}; the design has a state only for Charging, Discharging, Not charging and Full",
                status_path.display()
            ),
        };
        Reading { percent, charge }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A power_supply directory under the system temp dir, removed on drop.
    struct FakeSysfs(PathBuf);

    impl FakeSysfs {
        fn new(name: &str) -> FakeSysfs {
            let root = std::env::temp_dir().join(format!("sunday-ui-test-{}-{name}", std::process::id()));
            if root.exists() {
                fs::remove_dir_all(&root).unwrap();
            }
            fs::create_dir_all(&root).unwrap();
            FakeSysfs(root)
        }

        fn supply(&self, name: &str, attrs: &[(&str, &str)]) -> &FakeSysfs {
            let dir = self.0.join(name);
            fs::create_dir_all(&dir).unwrap();
            for (attr, value) in attrs {
                fs::write(dir.join(attr), format!("{value}\n")).unwrap();
            }
            self
        }
    }

    impl Drop for FakeSysfs {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn no_supplies_means_no_battery() {
        let s = FakeSysfs::new("empty");
        assert!(Battery::find_in(&s.0).is_none());
    }

    #[test]
    fn reads_the_system_battery_and_skips_mains_and_device_batteries() {
        let s = FakeSysfs::new("laptop");
        s.supply("ACAD", &[("type", "Mains"), ("online", "1")])
            .supply("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity", "40"), ("status", "Discharging")])
            .supply("BAT1", &[("type", "Battery"), ("capacity", "82"), ("status", "Not charging")]);
        let b = Battery::find_in(&s.0).expect("BAT1 is a system battery");
        assert_eq!(b.read(), Reading { percent: 82, charge: Charge::NotCharging });
    }

    #[test]
    fn reads_every_handled_status() {
        let s = FakeSysfs::new("statuses");
        for (status, charge) in [
            ("Charging", Charge::Charging),
            ("Discharging", Charge::Discharging),
            ("Not charging", Charge::NotCharging),
            ("Full", Charge::Full),
        ] {
            s.supply("BAT0", &[("type", "Battery"), ("capacity", "100"), ("status", status)]);
            let b = Battery::find_in(&s.0).unwrap();
            assert_eq!(b.read().charge, charge, "status {status:?}");
        }
    }

    #[test]
    #[should_panic(expected = "more than one system battery")]
    fn two_system_batteries_stop_the_program() {
        let s = FakeSysfs::new("two");
        s.supply("BAT0", &[("type", "Battery")]).supply("BAT1", &[("type", "Battery")]);
        Battery::find_in(&s.0);
    }

    #[test]
    #[should_panic(expected = "the design has a state only for")]
    fn an_unhandled_status_stops_the_program() {
        let s = FakeSysfs::new("unknown");
        s.supply("BAT0", &[("type", "Battery"), ("capacity", "50"), ("status", "Unknown")]);
        Battery::find_in(&s.0).unwrap().read();
    }

    #[test]
    #[should_panic(expected = "not a percentage")]
    fn a_capacity_above_100_stops_the_program() {
        let s = FakeSysfs::new("over");
        s.supply("BAT0", &[("type", "Battery"), ("capacity", "101"), ("status", "Full")]);
        Battery::find_in(&s.0).unwrap().read();
    }

    #[test]
    #[should_panic(expected = "cannot read")]
    fn a_missing_capacity_stops_the_program() {
        let s = FakeSysfs::new("nocap");
        s.supply("BAT0", &[("type", "Battery"), ("status", "Full")]);
        Battery::find_in(&s.0).unwrap().read();
    }
}
