//! Installing Sunday onto this computer's internal disk (docs/decisions.md D39). What the
//! Settings row shows. The installer, `sunday-install`, which the guard has systemd run, picks
//! the disk again by the same rule, and erases it.

use std::fs;
use std::path::{Path, PathBuf};

/// The disk Sunday would be installed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    /// "nvme0n1", or "sda"
    pub name: String,
    /// What its maker calls it, if it says.
    pub model: Option<String>,
    pub bytes: u64,
}

impl Disk {
    /// "Example SSD 1000GB (1 TB)", or "the internal disk (1 TB)" for one that doesn't say.
    pub fn described(&self) -> String {
        let what = self.model.as_deref().map_or_else(|| "the internal disk".to_owned(), str::to_owned);
        format!("{what} ({})", size(self.bytes))
    }
}

/// The whole of installing: where to, and how far it has got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    /// The disk, or why there's none to install on. Looked at once, when Home starts.
    pub target: Result<Disk, String>,
    pub now: Installing,
}

impl Default for Install {
    fn default() -> Install {
        Install { target: Err("Home hasn't looked for a disk".to_owned()), now: Installing::None }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Installing {
    #[default]
    None,
    Running,
    /// Sunday is on the disk. It starts from there once the stick is out.
    Done,
    Failed(String),
}

/// The word typed to confirm that the disk is erased.
pub const WORD: &str = "install";

/// Whether `typed` is the word.
pub fn confirmed(typed: &str) -> bool {
    typed.trim().eq_ignore_ascii_case(WORD)
}

/// The disk on this computer, from the device's /sys.
pub fn target() -> Result<Disk, String> {
    let root = rustix::fs::stat("/").map_err(|e| format!("Sunday can't tell which disk it runs from: {e}"))?;
    let device = (rustix::fs::major(root.st_dev), rustix::fs::minor(root.st_dev));
    find(Path::new("/sys"), device)
}

/// The computer's internal disk, NVMe or SATA, which isn't the one `root` (major, minor) is on.
/// With none or several Sunday says so rather than choosing.
pub fn find(sys: &Path, root: (u32, u32)) -> Result<Disk, String> {
    let partition = sys.join(format!("dev/block/{}:{}", root.0, root.1));
    let partition = fs::canonicalize(&partition).map_err(|e| format!("Sunday can't tell which disk it runs from: {}: {e}", partition.display()))?;
    let runs_from = partition.parent().and_then(Path::file_name).and_then(|name| name.to_str()).map(str::to_owned);
    let blocks = sys.join("block");
    let entries = fs::read_dir(&blocks).map_err(|e| format!("Sunday can't list the disks: {}: {e}", blocks.display()))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Sunday can't list the disks: {}: {e}", blocks.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if nvme_disk(&name) || (scsi_disk(&name) && internal(&entry.path())?) {
            names.push(name);
        }
    }
    names.sort();
    let name = match names.as_slice() {
        [] => return Err("This computer has no internal disk to install Sunday on.".to_owned()),
        [one] => one.clone(),
        several => return Err(format!("This computer has {} internal disks, and Sunday doesn't choose between them.", several.len())),
    };
    if runs_from.as_deref() == Some(name.as_str()) {
        return Err("Sunday runs from this computer's disk.".to_owned());
    }
    let disk = blocks.join(&name);
    let sectors = read(&disk.join("size"))?;
    let bytes = sectors.parse::<u64>().map_err(|e| format!("{}: \"{sectors}\": {e}", disk.join("size").display()))? * 512;
    let model = read(&disk.join("device/model")).ok().filter(|model| !model.is_empty());
    Ok(Disk { name, model, bytes })
}

/// "nvme0n1", not a partition ("nvme0n1p1") nor a controller's character device.
fn nvme_disk(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("nvme") else { return false };
    let Some((controller, namespace)) = rest.split_once('n') else { return false };
    !controller.is_empty() && controller.bytes().all(|b| b.is_ascii_digit()) && !namespace.is_empty() && namespace.bytes().all(|b| b.is_ascii_digit())
}

/// "sda", as the kernel names SATA disks, and USB ones too
fn scsi_disk(name: &str) -> bool {
    name.strip_prefix("sd").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_lowercase()))
}

/// Whether an "sd" disk is built in: it isn't on USB, nor a medium that is taken out.
fn internal(disk: &Path) -> Result<bool, String> {
    let device = fs::canonicalize(disk).map_err(|e| format!("Sunday can't tell where a disk is: {}: {e}", disk.display()))?;
    let usb = device.components().any(|part| part.as_os_str().to_str().and_then(|name| name.strip_prefix("usb")).is_some_and(|bus| !bus.is_empty() && bus.bytes().all(|b| b.is_ascii_digit())));
    Ok(!usb && read(&disk.join("removable"))? == "0")
}

fn read(path: &PathBuf) -> Result<String, String> {
    fs::read_to_string(path).map(|text| text.trim().to_owned()).map_err(|e| format!("{}: {e}", path.display()))
}

/// As disks are sold: "512 GB", "1 TB", "1.5 TB".
pub fn size(bytes: u64) -> String {
    const GB: u64 = 1_000_000_000;
    const TB: u64 = 1_000 * GB;
    if bytes >= TB {
        let tenths = (bytes * 10 + TB / 2) / TB;
        if tenths.is_multiple_of(10) { format!("{} TB", tenths / 10) } else { format!("{}.{} TB", tenths / 10, tenths % 10) }
    } else {
        format!("{} GB", (bytes + GB / 2) / GB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temporary_directory;
    use std::os::unix::fs::symlink;

    /// A /sys with a USB stick (sda) that Sunday runs from, and the disks named. Each test has
    /// its own `name`: they run at the same time.
    fn sys(name: &str, disks: &[(&str, u64, Option<&str>)]) -> PathBuf {
        let sys = temporary_directory(&format!("install-{name}"));
        let devices = sys.join("devices");
        fs::create_dir_all(devices.join("usb1/sda/sda2")).unwrap();
        fs::write(devices.join("usb1/sda/removable"), "0\n").unwrap();
        fs::create_dir_all(sys.join("dev/block")).unwrap();
        fs::create_dir_all(sys.join("block")).unwrap();
        symlink(devices.join("usb1/sda/sda2"), sys.join("dev/block/8:2")).unwrap();
        symlink(devices.join("usb1/sda"), sys.join("block/sda")).unwrap();
        for (name, sectors, model) in disks {
            let disk = devices.join("pci").join(name);
            fs::create_dir_all(disk.join(format!("{name}p1"))).unwrap();
            fs::create_dir_all(disk.join("device")).unwrap();
            fs::write(disk.join("removable"), "0\n").unwrap();
            fs::write(disk.join("size"), format!("{sectors}\n")).unwrap();
            if let Some(model) = model {
                fs::write(disk.join("device/model"), format!("{model}   \n")).unwrap();
            }
            symlink(&disk, sys.join("block").join(name)).unwrap();
            symlink(disk.join(format!("{name}p1")), sys.join("dev/block/259:1")).unwrap_or(());
        }
        sys
    }

    #[test]
    fn finds_the_one_nvme_disk() {
        let one = sys("one", &[("nvme0n1", 1_953_525_168, Some("Example SSD 1000GB"))]);
        let disk = find(&one, (8, 2)).unwrap();
        assert_eq!(disk, Disk { name: "nvme0n1".into(), model: Some("Example SSD 1000GB".into()), bytes: 1_953_525_168 * 512 });
        assert_eq!(disk.described(), "Example SSD 1000GB (1 TB)");
        let unnamed = sys("unnamed", &[("nvme0n1", 1_000_215_216, None)]);
        assert_eq!(find(&unnamed, (8, 2)).unwrap().described(), "the internal disk (512 GB)");
    }

    #[test]
    fn says_why_there_is_none() {
        assert_eq!(find(&sys("none", &[]), (8, 2)), Err("This computer has no internal disk to install Sunday on.".into()));
        let two = sys("two", &[("nvme0n1", 100, None), ("nvme1n1", 100, None)]);
        assert_eq!(find(&two, (8, 2)), Err("This computer has 2 internal disks, and Sunday doesn't choose between them.".into()));
        // Started from the NVMe disk itself
        let installed = sys("installed", &[("nvme0n1", 100, None)]);
        assert_eq!(find(&installed, (259, 1)), Err("Sunday runs from this computer's disk.".into()));
        assert!(find(&installed, (9, 9)).unwrap_err().starts_with("Sunday can't tell which disk it runs from"));
    }

    #[test]
    fn finds_a_sata_disk_beside_usb_ones() {
        let one = sys("sata", &[("sdb", 1_953_525_168, Some("Example SATA"))]);
        assert_eq!(find(&one, (8, 2)).unwrap().name, "sdb");
        // A slot for cards isn't on USB in every computer, but its medium is taken out.
        fs::write(one.join("block/sdb/removable"), "1\n").unwrap();
        assert!(find(&one, (8, 2)).unwrap_err().contains("no internal disk"));
        let both = sys("both", &[("nvme0n1", 100, None), ("sdb", 100, None)]);
        assert!(find(&both, (8, 2)).unwrap_err().contains("has 2 internal disks"));
    }

    #[test]
    fn names_only_whole_disks() {
        assert!(scsi_disk("sda") && scsi_disk("sdab"));
        assert!(!scsi_disk("sda1") && !scsi_disk("sd") && !scsi_disk("sr0") && !scsi_disk("nvme0n1"));
        assert!(nvme_disk("nvme0n1") && nvme_disk("nvme10n2"));
        assert!(!nvme_disk("nvme0n1p1") && !nvme_disk("nvme0") && !nvme_disk("sda") && !nvme_disk("nvmen1"));
    }

    #[test]
    fn sizes_as_disks_are_sold() {
        assert_eq!(size(512_110_190_592), "512 GB");
        assert_eq!(size(1_000_204_886_016), "1 TB");
        assert_eq!(size(2_000_398_934_016), "2 TB");
        assert_eq!(size(1_500_000_000_000), "1.5 TB");
    }

    #[test]
    fn the_word_is_install() {
        assert!(confirmed("install") && confirmed(" Install ") && !confirmed("instal") && !confirmed(""));
    }
}
