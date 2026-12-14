//! The files whose changes a program would lose if it were ended now. It tells the program that
//! started it, so that Home can ask before it ends it (docs/decisions.md D29).
//!
//! It is a pipe that the program inherits, also through Cage. Each line is a JSON array with all
//! of the names.

use std::io::{BufRead, BufReader, PipeWriter, Write, pipe};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::Command;

use rustix::io::{FdFlags, fcntl_setfd};

/// The number of the descriptor.
const VAR: &str = "SUNDAY_UNSAVED_FD";

/// The program's end.
pub struct Teller {
    to: PipeWriter,
    /// What it has said. The other side begins with nothing, too.
    said: Vec<String>,
}

impl Teller {
    /// Takes what the program was started with. Once, and before it starts a thread or another
    /// program. `None` when nobody wants to know, as when it wasn't Sunday that started it.
    pub fn take() -> Option<Teller> {
        let number = std::env::var_os(VAR)?;
        let number: RawFd = number.to_str().and_then(|it| it.parse().ok()).unwrap_or_else(|| panic!("{VAR} isn't a number: {number:?}"));
        // SAFETY: whoever sets the variable hands over the descriptor with it, and nothing else
        // in this program knows of it.
        let end = unsafe { OwnedFd::from_raw_fd(number) };
        fcntl_setfd(&end, FdFlags::CLOEXEC).unwrap_or_else(|e| panic!("descriptor {number} was not handed over: {e}"));
        Some(Teller { to: end.into(), said: Vec::new() })
    }

    /// Says which files they are now, if they are others than before.
    pub fn tell(&mut self, names: Vec<String>) {
        if names == self.said {
            return;
        }
        let mut line = serde_json::to_vec(&names).expect("names are JSON");
        line.push(b'\n');
        // Who started it ends it on its own way out, so there is nothing more to do here.
        if let Err(e) = self.to.write_all(&line) {
            log::error!("cannot say which files aren't saved: {e}");
        }
        self.said = names;
    }
}

/// Lets a command say it, and returns what it will have said each time. That ends with the
/// program, once the command is dropped.
pub fn listen(command: &mut Command) -> std::io::Result<impl Iterator<Item = Vec<String>> + Send + 'static> {
    let (from, to) = pipe()?;
    command.env(VAR, to.as_raw_fd().to_string());
    // SAFETY: between fork and exec, this makes one system call and allocates nothing.
    unsafe { command.pre_exec(move || Ok(fcntl_setfd(&to, FdFlags::empty())?)) };
    let read = |line: std::io::Result<String>| {
        let line = line.inspect_err(|e| log::error!("cannot hear which files aren't saved: {e}")).ok()?;
        serde_json::from_str(&line).inspect_err(|e| log::error!("{line:?} isn't a list of files: {e}")).ok()
    };
    Ok(BufReader::new(from).lines().map_while(read))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_heard_through_another() {
        let mut command = Command::new("sh");
        command.args(["-c", r#"sh -c "echo '[\"a b\",\"c\"]' > /dev/fd/$SUNDAY_UNSAVED_FD"; echo '[]' > /dev/fd/$SUNDAY_UNSAVED_FD"#]);
        let heard = listen(&mut command).expect("a pipe");
        let mut child = command.spawn().expect("a shell");
        drop(command);
        assert_eq!(heard.collect::<Vec<_>>(), [vec!["a b".to_owned(), "c".into()], vec![]], "and it ends with the program");
        assert!(child.wait().expect("it was started").success());
    }

    #[test]
    fn only_news_is_told() {
        let (from, to) = pipe().expect("a pipe");
        let mut teller = Teller { to, said: Vec::new() };
        for names in [vec![], vec!["two\nlines".to_owned()], vec!["two\nlines".to_owned()], vec![]] {
            teller.tell(names);
        }
        drop(teller);
        let lines: Vec<String> = BufReader::new(from).lines().map(|line| line.expect("a line")).collect();
        assert_eq!(lines, [r#"["two\nlines"]"#, "[]"]);
    }
}
