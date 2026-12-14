//! The keys that work everywhere, whatever is on the screen: the power button, Super+L, which
//! locks, and those for brightness and volume. And whether anybody uses the device at all: of
//! everything else that is typed or touched, only that it happened goes any further.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::inotify;
use rustix::io::Errno;
use rustix::ioctl::{Getter, ioctl, opcode};
use sunday_guard::Turn;

use crate::watch::Heard;

const DEVICES: &str = "/dev/input";
/// Use is told this often at most.
const TELL_AGAIN: Duration = Duration::from_secs(1);
/// A touchpad sends something a hundred times a second, and one a few seconds is enough to know
/// that it is used.
const TOUCHPAD_AGAIN: Duration = Duration::from_secs(5);

/// linux/input-event-codes.h
const EV_KEY: u16 = 1;
const KEY_A: u16 = 30;
const KEY_L: u16 = 38;
const KEY_MUTE: u16 = 113;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_POWER: u16 = 116;
const KEY_LEFTMETA: u16 = 125;
const KEY_RIGHTMETA: u16 = 126;
const KEY_BRIGHTNESSDOWN: u16 = 224;
const KEY_BRIGHTNESSUP: u16 = 225;
const BTN_LEFT: u16 = 0x110;
const BTN_TOUCH: u16 = 0x14a;

/// A bit for each key that a device can have (KEY_CNT is 0x300).
type Keys = [u8; 96];
/// struct input_event on a 64-bit system: 16 bytes of time, then type, code and value.
const EVENT: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Device {
    /// Each press counts.
    Keys,
    /// Only that it is used.
    Pointer,
}

fn device(keys: &Keys) -> Option<Device> {
    let has = |key: u16| keys[usize::from(key / 8)] & (1 << (key % 8)) != 0;
    if [KEY_A, KEY_POWER, KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESSUP, KEY_MUTE, KEY_VOLUMEDOWN, KEY_VOLUMEUP].into_iter().any(has) {
        Some(Device::Keys)
    } else if [BTN_LEFT, BTN_TOUCH].into_iter().any(has) {
        Some(Device::Pointer)
    } else {
        None
    }
}

/// What an event means, if it is more than use. `held` is which Super keys are down.
fn key(event: &[u8; EVENT], held: &mut [bool; 2]) -> Option<Heard> {
    let [kind, code] = [16, 18].map(|at| u16::from_ne_bytes([event[at], event[at + 1]]));
    let value = i32::from_ne_bytes([event[20], event[21], event[22], event[23]]);
    // 1 is a press, and 2 its repetition while the key is held.
    match (kind, code, value) {
        (EV_KEY, KEY_LEFTMETA, _) => {
            held[0] = value != 0;
            None
        }
        (EV_KEY, KEY_RIGHTMETA, _) => {
            held[1] = value != 0;
            None
        }
        (EV_KEY, KEY_L, 1) if held.contains(&true) => Some(Heard::LockKeys),
        (EV_KEY, KEY_POWER, 1) => Some(Heard::PowerButton),
        (EV_KEY, KEY_BRIGHTNESSDOWN, 1 | 2) => Some(Heard::Brighter(false)),
        (EV_KEY, KEY_BRIGHTNESSUP, 1 | 2) => Some(Heard::Brighter(true)),
        (EV_KEY, KEY_MUTE, 1) => Some(Heard::Volume(Turn::Off)),
        (EV_KEY, KEY_VOLUMEDOWN, 1 | 2) => Some(Heard::Volume(Turn::Down)),
        (EV_KEY, KEY_VOLUMEUP, 1 | 2) => Some(Heard::Volume(Turn::Up)),
        _ => None,
    }
}

/// Reads every device there is, and those that come. Returns only with an error.
pub fn run(heard: &Sender<Heard>) -> io::Result<()> {
    let watch = inotify::init(inotify::CreateFlags::CLOEXEC)?;
    // Before the first look, so that nothing comes unseen in between.
    inotify::add_watch(&watch, DEVICES, inotify::WatchFlags::CREATE)?;
    let open: Arc<Mutex<HashSet<PathBuf>>> = Arc::default();
    let mut buffer = [MaybeUninit::uninit(); 4096];
    let mut news = inotify::Reader::new(&watch, &mut buffer);
    loop {
        for entry in fs::read_dir(DEVICES)? {
            let path = entry?.path();
            if path.file_name().is_some_and(|name| name.as_encoded_bytes().starts_with(b"event")) && open.lock().expect("no thread panics with it").insert(path.clone()) {
                let (heard, open) = (heard.clone(), open.clone());
                thread::spawn(move || {
                    if let Err(e) = follow(&path, &heard) {
                        log::warn!("{}: {e}", path.display());
                    }
                    open.lock().expect("no thread panics with it").remove(&path);
                });
            }
        }
        news.next()?;
    }
}

/// Reads a device until it is gone.
fn follow(path: &Path, heard: &Sender<Heard>) -> io::Result<()> {
    let mut file = File::open(path)?;
    // SAFETY: EVIOCGBIT(EV_KEY) writes at most as many bytes as its number says, which is made
    // from the size of the array.
    let keys: Keys = unsafe { ioctl(&file, Getter::<{ opcode::read::<Keys>(b'E', 0x20 + EV_KEY as u8) }, Keys>::new())? };
    let Some(device) = device(&keys) else { return Ok(()) };
    log::info!("{}: {device:?}", path.display());
    let mut told: Option<Instant> = None;
    let mut held = [false; 2];
    let mut buffer = [0; EVENT * 64];
    loop {
        let read = match file.read(&mut buffer) {
            // It was unplugged.
            Err(e) if e.raw_os_error() == Some(Errno::NODEV.raw_os_error()) => return Ok(()),
            read => read?,
        };
        let (events, _) = buffer[..read].as_chunks::<EVENT>();
        let mut pressed = false;
        if device == Device::Keys {
            for event in events {
                if let Some(key) = key(event, &mut held) {
                    pressed = true;
                    tell(heard, key);
                }
            }
        }
        if !pressed && told.is_none_or(|told| told.elapsed() >= TELL_AGAIN) {
            told = Some(Instant::now());
            tell(heard, Heard::Used);
        }
        if device == Device::Pointer {
            thread::sleep(TOUCHPAD_AGAIN);
        }
    }
}

fn tell(to: &Sender<Heard>, heard: Heard) {
    to.send(heard).expect("the guard listens as long as it runs");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(all: &[u16]) -> Keys {
        let mut keys = [0; 96];
        for key in all {
            keys[usize::from(key / 8)] |= 1 << (key % 8);
        }
        keys
    }

    fn event(kind: u16, code: u16, value: i32) -> [u8; EVENT] {
        let mut event = [7; EVENT];
        event[16..18].copy_from_slice(&kind.to_ne_bytes());
        event[18..20].copy_from_slice(&code.to_ne_bytes());
        event[20..24].copy_from_slice(&value.to_ne_bytes());
        event
    }

    #[test]
    fn knows_which_devices_matter() {
        assert_eq!(device(&keys(&[KEY_A, KEY_POWER])), Some(Device::Keys));
        assert_eq!(device(&keys(&[KEY_BRIGHTNESSUP])), Some(Device::Keys));
        assert_eq!(device(&keys(&[KEY_MUTE])), Some(Device::Keys), "a headset");
        assert_eq!(device(&keys(&[BTN_LEFT, BTN_TOUCH])), Some(Device::Pointer));
        assert_eq!(device(&keys(&[])), None, "a lid, or the socket for headphones");
    }

    #[test]
    fn only_these_keys_are_told_apart() {
        let key = |event: &_| key(event, &mut [false; 2]);
        assert_eq!(key(&event(EV_KEY, KEY_POWER, 1)), Some(Heard::PowerButton));
        assert_eq!(key(&event(EV_KEY, KEY_POWER, 0)), None);
        assert_eq!(key(&event(EV_KEY, KEY_BRIGHTNESSUP, 2)), Some(Heard::Brighter(true)));
        assert_eq!(key(&event(EV_KEY, KEY_BRIGHTNESSDOWN, 1)), Some(Heard::Brighter(false)));
        assert_eq!(key(&event(EV_KEY, KEY_VOLUMEUP, 2)), Some(Heard::Volume(Turn::Up)));
        assert_eq!(key(&event(EV_KEY, KEY_VOLUMEDOWN, 1)), Some(Heard::Volume(Turn::Down)));
        assert_eq!(key(&event(EV_KEY, KEY_MUTE, 1)), Some(Heard::Volume(Turn::Off)));
        assert_eq!(key(&event(EV_KEY, KEY_MUTE, 2)), None, "it would go on and off");
        assert_eq!(key(&event(EV_KEY, KEY_A, 1)), None);
        assert_eq!(key(&event(3, KEY_POWER, 1)), None, "not a key");
    }

    #[test]
    fn super_and_l_lock() {
        let mut held = [false; 2];
        let mut press = |code, value| key(&event(EV_KEY, code, value), &mut held);
        assert_eq!(press(KEY_L, 1), None);
        for side in [KEY_LEFTMETA, KEY_RIGHTMETA] {
            assert_eq!(press(side, 1), None);
            assert_eq!(press(side, 2), None, "it repeats");
            assert_eq!(press(KEY_L, 1), Some(Heard::LockKeys));
            assert_eq!(press(KEY_L, 2), None);
            assert_eq!(press(side, 0), None);
            assert_eq!(press(KEY_L, 1), None);
        }
    }
}
