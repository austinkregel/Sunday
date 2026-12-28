//! Whether the device is locked, and the power menu, as far as Home knows. The guard decides
//! (guard/), and the worker waits for the key.

use sunday_guard::Ask;

use crate::guard::Handle;
use crate::model::KeyPhase;

/// A frame is heard of before it is drawn, so the second one means that the first is there.
const FRAMES: u8 = 2;

/// The power menu, which lies over any screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Menu {
    Choose {
        /// Why the last choice didn't work.
        problem: Option<String>,
    },
    /// Something would be lost.
    Sure(Way),
}

/// What ends everything on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Restart,
    PowerOff,
}

impl Way {
    pub fn ask(self) -> Ask {
        match self {
            Way::Restart => Ask::Restart,
            Way::PowerOff => Ask::PowerOff,
        }
    }
}

#[derive(Default)]
pub struct Lock {
    guard: Option<Handle>,
    /// `None` until the guard has said so.
    locked: Option<bool>,
    /// Whether somebody is signed in, once that is known. The guard remembers it, and hears it
    /// again when it was started again.
    owned: Option<bool>,
    gone: Option<String>,
    /// The key that the lock screen waits for.
    pub key: KeyPhase,
    /// A key is known here that opens it.
    known: bool,
    /// How many more frames have to be drawn before the lock screen can be seen for sure. The
    /// guard waits for that before the device sleeps.
    uncovered: u8,
    pub menu: Option<Menu>,
    /// After how many seconds without use the device locks, as the guard has said.
    pub after: Option<u32>,
    /// The same for sleeping by itself. The inner `None` is never.
    pub sleeps: Option<Option<u32>>,
}

impl Lock {
    pub fn is_known(&self) -> bool {
        self.locked.is_some()
    }

    pub fn is_locked(&self) -> bool {
        self.locked == Some(true)
    }

    /// The person has shown that it is them, or there is nobody.
    pub fn is_open(&self) -> bool {
        self.locked == Some(false)
    }

    pub fn can_lock(&self) -> bool {
        self.is_open() && self.owned == Some(true)
    }

    /// While somebody signs in to unlock, whether they can go back to a key that is known.
    pub fn can_go_back(&self) -> bool {
        self.is_locked() && self.known
    }

    pub fn begin(&mut self, guard: Handle) {
        if let Some(owned) = self.owned {
            guard.send(Ask::Owned(owned));
        }
        (self.guard, self.gone) = (Some(guard), None);
    }

    pub fn gone(&mut self, why: String) {
        (self.guard, self.gone) = (None, Some(why));
    }

    pub fn gone_why(&self) -> Option<&str> {
        self.gone.as_deref()
    }

    pub fn set(&mut self, locked: bool) {
        self.uncovered = if locked { FRAMES } else { 0 };
        if self.locked.replace(locked) != Some(locked) {
            (self.key, self.known) = (KeyPhase::default(), false);
        }
    }

    pub fn owned(&mut self, owned: bool) {
        if self.owned.replace(owned) != Some(owned) {
            self.ask(Ask::Owned(owned));
        }
    }

    pub fn waits_for_key(&mut self, email: String) {
        self.known = true;
        // The same wait, with a fresh challenge, doesn't disturb the screen.
        if self.key.email != email || self.key.stopped.is_some() {
            self.key = KeyPhase { email, ..KeyPhase::default() };
        }
    }

    /// Somebody else signs in.
    pub fn forget_key(&mut self) {
        self.known = false;
    }

    /// If the guard isn't there, it says when it is back how things are.
    pub fn ask(&self, ask: Ask) {
        if let Some(guard) = &self.guard {
            guard.send(ask);
        }
    }

    pub fn is_uncovered(&self) -> bool {
        self.uncovered > 0
    }

    /// A frame begins.
    pub fn frame(&mut self) {
        if self.uncovered > 0 {
            self.uncovered -= 1;
            if self.uncovered == 0 {
                self.ask(Ask::Covered);
            }
        }
    }
}
