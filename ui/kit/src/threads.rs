//! What threads that wait need: an end for the program when one of them fails, and the time
//! between tries.

use std::thread;
use std::time::Duration;

/// Without its threads the screen would stay as it is for ever, so a panic in one ends
/// the program, as a panic on the main thread does.
pub struct AbortOnPanic;

impl Drop for AbortOnPanic {
    fn drop(&mut self) {
        if thread::panicking() {
            std::process::abort();
        }
    }
}

/// The waits between failed tries: 2, 4, 8 seconds and so on, up to the longest.
pub struct Backoff {
    next: u64,
    longest: u64,
}

impl Backoff {
    const FIRST: u64 = 2;

    pub fn up_to(longest: u64) -> Backoff {
        Backoff { next: Self::FIRST, longest }
    }

    pub fn wait(&mut self) -> Duration {
        let wait = self.next;
        self.next = (wait * 2).min(self.longest);
        Duration::from_secs(wait)
    }

    pub fn reset(&mut self) {
        self.next = Self::FIRST;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_slow_down() {
        let mut backoff = Backoff::up_to(30);
        let waits: Vec<u64> = (0..6).map(|_| backoff.wait().as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 16, 30, 30]);
        backoff.reset();
        assert_eq!(backoff.wait().as_secs(), 2);
    }
}
