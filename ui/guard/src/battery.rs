//! The system battery, read from sysfs.
//!
//! Attribute meanings are the kernel's (Documentation/ABI/testing/sysfs-class-power). Having no
//! system battery is normal. Not being able to read one can pass: the kernel answers that there
//! is no such device while the battery isn't ready, as right after a sleep. So that is the
//! caller's to report, and to try again.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const DIRECTORY: &str = "/sys/class/power_supply";

/// The design's steps, in percent (TopBar, BatteryNotice): low, almost empty, and so empty that
/// the device switches off before it stops by itself.
pub const LOW: u8 = 20;
pub const CRITICAL: u8 = 10;
pub const EMPTY: u8 = 3;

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
    /// The battery doesn't say.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// 0 to 100, from `capacity`.
    pub percent: u8,
    pub charge: Charge,
}

fn read(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(s.trim_end_matches('\n').to_owned()),
        Err(e) => Err(io::Error::new(e.kind(), format!("cannot read {}: {e}", path.display()))),
    }
}

impl Battery {
    /// Finds the system battery. Supplies whose `scope` is `Device` (a mouse,
    /// a keyboard) power something else and are not counted.
    pub fn find(directory: &Path) -> io::Result<Option<Battery>> {
        let mut found: Vec<PathBuf> = Vec::new();
        for entry in fs::read_dir(directory)? {
            let dir = entry?.path();
            if read(&dir.join("type"))? != "Battery" {
                continue;
            }
            match read(&dir.join("scope")) {
                Ok(scope) if scope == "Device" => continue,
                // The kernel creates it only for some supplies.
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => found.push(dir),
            }
        }
        found.sort();
        match found.as_slice() {
            [] => Ok(None),
            [only] => Ok(Some(Battery { dir: only.clone() })),
            more => Err(io::Error::other(format!("there is more than one system battery, and the design shows one: {more:?}"))),
        }
    }

    pub fn read(&self) -> io::Result<Reading> {
        let path = self.dir.join("capacity");
        let capacity = read(&path)?;
        let percent = capacity.parse().ok().filter(|percent| *percent <= 100);
        let percent = percent.ok_or_else(|| io::Error::other(format!("{} holds {capacity:?}, not a percentage", path.display())))?;
        let path = self.dir.join("status");
        let charge = match read(&path)?.as_str() {
            "Charging" => Charge::Charging,
            "Discharging" => Charge::Discharging,
            "Not charging" => Charge::NotCharging,
            "Full" => Charge::Full,
            "Unknown" => Charge::Unknown,
            other => return Err(io::Error::other(format!("{} holds {other:?}, which the kernel doesn't document", path.display()))),
        };
        Ok(Reading { percent, charge })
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
        assert!(Battery::find(&s.0).unwrap().is_none());
    }

    #[test]
    fn reads_the_system_battery_and_skips_mains_and_device_batteries() {
        let s = FakeSysfs::new("laptop");
        s.supply("ACAD", &[("type", "Mains"), ("online", "1")])
            .supply("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity", "40"), ("status", "Discharging")])
            .supply("BAT1", &[("type", "Battery"), ("capacity", "82"), ("status", "Not charging")]);
        let b = Battery::find(&s.0).unwrap().expect("BAT1 is a system battery");
        assert_eq!(b.read().unwrap(), Reading { percent: 82, charge: Charge::NotCharging });
    }

    #[test]
    fn reads_every_handled_status() {
        let s = FakeSysfs::new("statuses");
        for (status, charge) in [
            ("Charging", Charge::Charging),
            ("Discharging", Charge::Discharging),
            ("Not charging", Charge::NotCharging),
            ("Full", Charge::Full),
            ("Unknown", Charge::Unknown),
        ] {
            s.supply("BAT0", &[("type", "Battery"), ("capacity", "100"), ("status", status)]);
            let b = Battery::find(&s.0).unwrap().unwrap();
            assert_eq!(b.read().unwrap().charge, charge, "status {status:?}");
        }
    }

    #[test]
    fn says_what_it_cannot_use() {
        let s = FakeSysfs::new("unusable");
        let why = |attrs: &[(&str, &str)]| {
            s.supply("BAT0", attrs);
            Battery::find(&s.0).unwrap().unwrap().read().unwrap_err().to_string()
        };
        assert!(why(&[("type", "Battery"), ("status", "Full")]).contains("capacity"));
        assert!(why(&[("capacity", "101")]).contains("not a percentage"));
        assert!(why(&[("capacity", "50"), ("status", "Broken")]).contains("Broken"));
        s.supply("BAT1", &[("type", "Battery")]);
        assert!(Battery::find(&s.0).unwrap_err().to_string().contains("more than one"));
    }
}
