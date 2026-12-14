//! Which virtual console is on the screen, and keeping it there. While the kernel holds the
//! consoles (`VT_LOCKSWITCH`), nothing switches them: not Ctrl+Alt+Fn, which logind does for
//! Cage, and not the maintenance login's console. It holds them until it is told to stop, also
//! when the guard ends.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::OFlags;
use rustix::ioctl::{IntegerSetter, NoArg, Opcode, ioctl};

const CONSOLE: &str = "/dev/tty0";
const SHOWN: &str = "/sys/class/tty/tty0/active";
const HOME: usize = 1;
/// linux/vt.h
const VT_ACTIVATE: Opcode = 0x5606;
const VT_LOCKSWITCH: Opcode = 0x560B;
const VT_UNLOCKSWITCH: Opcode = 0x560C;

/// logind has to take the screen from the program on the console before.
const SWITCHES_WITHIN: Duration = Duration::from_secs(3);
const LOOK_AGAIN: Duration = Duration::from_millis(10);

pub struct Consoles(File);

impl Consoles {
    pub fn open() -> io::Result<Consoles> {
        let no_controlling_terminal = OFlags::NOCTTY.bits() as i32;
        OpenOptions::new().read(true).write(true).custom_flags(no_controlling_terminal).open(CONSOLE).map(Consoles)
    }

    fn is_home(&self) -> io::Result<bool> {
        Ok(fs::read_to_string(SHOWN)?.trim() == format!("tty{HOME}"))
    }

    /// Puts Home's console on the screen.
    pub fn show_home(&self) -> io::Result<()> {
        self.show_home_by(Instant::now() + SWITCHES_WITHIN)
    }

    fn show_home_by(&self, end: Instant) -> io::Result<()> {
        if self.is_home()? {
            return Ok(());
        }
        // SAFETY: the request takes the console's number itself, not a pointer.
        unsafe { ioctl(&self.0, IntegerSetter::<VT_ACTIVATE>::new_usize(HOME))? };
        while !self.is_home()? {
            if Instant::now() >= end {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the console on the screen doesn't give way to Home's"));
            }
            thread::sleep(LOOK_AGAIN);
        }
        Ok(())
    }

    /// Puts Home's console on the screen and keeps it there.
    pub fn hold_home(&self) -> io::Result<()> {
        let end = Instant::now() + SWITCHES_WITHIN;
        loop {
            self.show_home_by(end)?;
            // SAFETY: the request takes no argument.
            unsafe { ioctl(&self.0, NoArg::<VT_LOCKSWITCH>::new())? };
            // Somebody can have switched in between, and then that console would be held.
            if self.is_home()? {
                return Ok(());
            }
            self.release()?;
        }
    }

    pub fn release(&self) -> io::Result<()> {
        // SAFETY: the request takes no argument.
        unsafe { ioctl(&self.0, NoArg::<VT_UNLOCKSWITCH>::new())? };
        Ok(())
    }
}
