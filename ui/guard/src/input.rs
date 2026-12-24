//! The keys that work everywhere, whatever is on the screen: the power button, Super+L, which
//! locks, and those for brightness and volume. And whether anybody uses the device at all: of
//! everything else that is typed, touched or played with, only that it happened goes any further.

use std::collections::{HashMap, HashSet};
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
use rustix::ioctl::{Getter, Ioctl, IoctlOutput, Opcode, ioctl, opcode};
use sunday_guard::Turn;

use crate::watch::Heard;

const DEVICES: &str = "/dev/input";
/// Use is told this often at most.
const TELL_AGAIN: Duration = Duration::from_secs(1);
/// A touchpad sends something a hundred times a second, and one a few seconds is enough to know
/// that it is used.
const TOUCHPAD_AGAIN: Duration = Duration::from_secs(5);

/// An axis of a gamepad has to go this part of its whole way to count. A stick that nobody
/// touches is never quite still, and one that is worn rests beside its middle.
const MOVES_BY: i64 = 8;

/// linux/input-event-codes.h
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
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
const BTN_JOYSTICK: u16 = 0x120;
const BTN_GAMEPAD: u16 = 0x130;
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
    /// The same, and only its buttons and clear movements are use.
    Gamepad,
}

fn device(keys: &Keys) -> Option<Device> {
    let has = |key: u16| keys[usize::from(key / 8)] & (1 << (key % 8)) != 0;
    // Before the others: some have a few keys of a keyboard too.
    if [BTN_JOYSTICK, BTN_GAMEPAD].into_iter().any(has) && !has(KEY_A) {
        Some(Device::Gamepad)
    } else if [KEY_A, KEY_POWER, KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESSUP, KEY_MUTE, KEY_VOLUMEDOWN, KEY_VOLUMEUP].into_iter().any(has) {
        Some(Device::Keys)
    } else if [BTN_LEFT, BTN_TOUCH].into_iter().any(has) {
        Some(Device::Pointer)
    } else {
        None
    }
}

/// EVIOCGABS: struct input_absinfo of one axis.
struct AxisInfo {
    axis: u16,
    /// value, minimum, maximum, fuzz, flat, resolution
    info: [i32; 6],
}

// SAFETY: the kernel writes one input_absinfo, which is 6 numbers of 32 bits, where `as_ptr`
// points, and the opcode says so.
unsafe impl Ioctl for AxisInfo {
    type Output = [i32; 6];
    const IS_MUTATING: bool = true;

    fn opcode(&self) -> Opcode {
        opcode::read::<[i32; 6]>(b'E', 0x40 + u8::try_from(self.axis).expect("there are 64 axes"))
    }

    fn as_ptr(&mut self) -> *mut std::ffi::c_void {
        self.info.as_mut_ptr().cast()
    }

    unsafe fn output_from_ptr(_: IoctlOutput, info: *mut std::ffi::c_void) -> rustix::io::Result<[i32; 6]> {
        // SAFETY: it is what `as_ptr` gave, filled in.
        Ok(unsafe { *info.cast::<[i32; 6]>() })
    }
}

/// How far an axis goes from one end to the other.
fn reach(file: &File, axis: u16) -> io::Result<i64> {
    // SAFETY: see AxisInfo.
    let [_, min, max, ..] = unsafe { ioctl(file, AxisInfo { axis, info: [0; 6] })? };
    Ok(i64::from(max) - i64::from(min))
}

struct Axis {
    reach: i64,
    /// Where it was when it last counted as moved.
    at: i32,
}

/// Where the sticks and triggers of a gamepad were.
#[derive(Default)]
struct Gamepad(HashMap<u16, Axis>);

impl Gamepad {
    /// Whether somebody did something with it.
    fn is_used(&mut self, events: &[[u8; EVENT]], reach: impl Fn(u16) -> io::Result<i64>) -> io::Result<bool> {
        let mut used = false;
        for event in events {
            let (kind, code, value) = parts(event);
            match kind {
                EV_KEY => used = true,
                EV_ABS => match self.0.get_mut(&code) {
                    Some(axis) if (i64::from(value) - i64::from(axis.at)).abs() * MOVES_BY >= axis.reach => {
                        axis.at = value;
                        used = true;
                    }
                    Some(_) => {}
                    // The first thing it says is where it rests.
                    None => drop(self.0.insert(code, Axis { reach: reach(code)?, at: value })),
                },
                _ => {}
            }
        }
        Ok(used)
    }
}

/// Type, code and value.
fn parts(event: &[u8; EVENT]) -> (u16, u16, i32) {
    let [kind, code] = [16, 18].map(|at| u16::from_ne_bytes([event[at], event[at + 1]]));
    (kind, code, i32::from_ne_bytes([event[20], event[21], event[22], event[23]]))
}

/// What an event means, if it is more than use. `held` is which Super keys are down.
fn key(event: &[u8; EVENT], held: &mut [bool; 2]) -> Option<Heard> {
    // 1 is a press, and 2 its repetition while the key is held.
    let (kind, code, value) = parts(event);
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
    let mut gamepad = Gamepad::default();
    let mut buffer = [0; EVENT * 64];
    loop {
        let read = match file.read(&mut buffer) {
            // It was unplugged.
            Err(e) if e.raw_os_error() == Some(Errno::NODEV.raw_os_error()) => return Ok(()),
            read => read?,
        };
        let (events, _) = buffer[..read].as_chunks::<EVENT>();
        if device == Device::Gamepad && !gamepad.is_used(events, |axis| reach(&file, axis))? {
            continue;
        }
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
        assert_eq!(device(&keys(&[BTN_GAMEPAD, KEY_VOLUMEUP])), Some(Device::Gamepad));
        assert_eq!(device(&keys(&[BTN_JOYSTICK])), Some(Device::Gamepad));
        assert_eq!(device(&keys(&[KEY_A, BTN_GAMEPAD])), Some(Device::Keys), "a keyboard that says it is everything");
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
    fn a_gamepad_that_lies_there_isnt_used() {
        let mut gamepad = Gamepad::default();
        let mut used = |kind, code, value| gamepad.is_used(&[event(kind, code, value)], |axis| Ok(if axis == 0x10 { 2 } else { 255 })).unwrap();
        assert!(!used(EV_ABS, 0, 131), "where the stick rests");
        for value in [128, 134, 126, 131] {
            assert!(!used(EV_ABS, 0, value), "it is never quite still");
        }
        assert!(!used(0, 0, 0), "the end of a report");
        assert!(used(EV_ABS, 0, 170), "somebody moves it");
        assert!(!used(EV_ABS, 0, 172));
        assert!(used(EV_ABS, 0, 131), "and lets go");
        assert!(!used(EV_ABS, 0x10, 0), "the D-pad");
        assert!(used(EV_ABS, 0x10, -1));
        assert!(used(EV_KEY, BTN_GAMEPAD, 1));
    }

    #[test]
    fn an_axis_that_cant_be_asked_about_is_said() {
        let asked = Gamepad::default().is_used(&[event(EV_ABS, 0, 1)], |_| Err(io::Error::other("no")));
        assert!(asked.is_err());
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
