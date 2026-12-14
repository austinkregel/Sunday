//! The brightness of the built-in screen, in steps that look alike.
//!
//! The eye sees the difference between little light and very little better than between much
//! and very much. So the level that people see is the square root of the share of the light:
//! half of it is a quarter of the light.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const DIRECTORY: &str = "/sys/class/backlight";
/// How much one press of a key changes, in percent.
pub const STEP: u32 = 5;
/// The keys never make the screen dark: that looks like a device that is off.
pub const LEAST: u32 = 5;

#[derive(Debug, Clone)]
pub struct Backlight {
    directory: PathBuf,
    most: u32,
}

impl Backlight {
    /// The one of the built-in screen. `None` if there is none, as on a desktop.
    pub fn find(class: &Path) -> io::Result<Option<Backlight>> {
        let mut all = match fs::read_dir(class) {
            Ok(entries) => entries.map(|entry| Ok(entry?.path())).collect::<io::Result<Vec<_>>>()?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        all.sort();
        match all.as_slice() {
            [] => Ok(None),
            [only] => Ok(Some(Backlight { directory: only.clone(), most: number(&only.join("max_brightness"))?.max(1) })),
            more => Err(io::Error::other(format!("there are {} backlights, and it isn't known which is the screen's: {more:?}", more.len()))),
        }
    }

    /// The level now, in percent.
    pub fn level(&self) -> io::Result<u32> {
        Ok(level(number(&self.directory.join("brightness"))?, self.most))
    }

    /// One press of a key.
    pub fn step(&self, up: bool) -> io::Result<()> {
        let file = self.directory.join("brightness");
        fs::write(&file, pressed(number(&file)?, self.most, up).to_string())
    }

    /// Switches the light off, or back on at the level it had.
    pub fn light(&self, on: bool) -> io::Result<()> {
        // FB_BLANK_UNBLANK and FB_BLANK_POWERDOWN
        fs::write(self.directory.join("bl_power"), if on { "0" } else { "4" })
    }
}

fn number(path: &Path) -> io::Result<u32> {
    let text = fs::read_to_string(path)?;
    text.trim().parse().map_err(|e| io::Error::other(format!("{} is {text:?}: {e}", path.display())))
}

fn level(raw: u32, most: u32) -> u32 {
    ((f64::from(raw) / f64::from(most)).sqrt() * 100.0).round() as u32
}

fn raw(level: u32, most: u32) -> u32 {
    let share = f64::from(level) / 100.0;
    ((share * share * f64::from(most)).round() as u32).max(1)
}

/// What the light is after a press. It always changes, also where the light has few steps of
/// its own.
fn pressed(now: u32, most: u32, up: bool) -> u32 {
    let next = raw(next(level(now, most), up), most);
    if up { next.max(now + 1).min(most) } else { next.min(now.saturating_sub(1)).max(raw(LEAST, most)) }
}

/// The next step, also from a level between two.
fn next(level: u32, up: bool) -> u32 {
    let next = if up { (level / STEP + 1) * STEP } else { level.div_ceil(STEP).saturating_sub(1) * STEP };
    next.clamp(LEAST, 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_all_the_way_and_back() {
        for most in [15, 255, 400, 1200, 96000] {
            let least = raw(LEAST, most);
            for up in [true, false] {
                let (mut at, end) = if up { (least, most) } else { (most, least) };
                let mut presses = 0;
                while at != end {
                    let next = pressed(at, most, up);
                    assert!(if up { next > at } else { next < at }, "{at} of {most} stays");
                    at = next;
                    presses += 1;
                }
                assert!(presses <= 20, "{presses} for {most}");
                assert_eq!(pressed(at, most, up), at);
                assert!(at > 0, "the screen never goes dark");
            }
        }
    }

    #[test]
    fn a_level_between_two_steps_goes_to_the_nearest_in_that_direction() {
        assert_eq!((next(52, true), next(52, false)), (55, 50));
        assert_eq!((next(50, true), next(50, false)), (55, 45));
        assert_eq!((next(0, false), next(5, false), next(100, true)), (5, 5, 100));
    }

    #[test]
    fn writes_what_the_kernel_reads() {
        let class = std::env::temp_dir().join(format!("sunday-backlight-{}", std::process::id()));
        let _ = fs::remove_dir_all(&class);
        assert!(Backlight::find(&class).unwrap().is_none());
        let screen = class.join("intel_backlight");
        fs::create_dir_all(&screen).unwrap();
        fs::write(screen.join("max_brightness"), "400\n").unwrap();
        fs::write(screen.join("brightness"), "100\n").unwrap();
        let light = Backlight::find(&class).unwrap().unwrap();
        assert_eq!(light.level().unwrap(), 50);
        light.step(true).unwrap();
        assert_eq!(light.level().unwrap(), 55);
        assert_eq!(fs::read_to_string(screen.join("brightness")).unwrap(), "121");
        light.light(false).unwrap();
        assert_eq!(fs::read_to_string(screen.join("bl_power")).unwrap(), "4");
        fs::create_dir(class.join("second")).unwrap();
        assert!(Backlight::find(&class).is_err(), "it doesn't guess");
        fs::remove_dir_all(&class).unwrap();
    }
}
