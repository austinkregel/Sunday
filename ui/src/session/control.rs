//! The session's end of its socket: Home's orders come in, and each report goes to the
//! Home that is connected. Home can end and come back while the session goes on.

use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::os::fd::{AsFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rustix::io::{FdFlags, fcntl_setfd};
use sunday_kit::terminal::{self, Reports};

use super::{Open, Order, Report, State, say};
use crate::threads::AbortOnPanic;

/// systemd hands over the socket as the first descriptor after the standard ones
/// (sd_listen_fds(3)).
const SOCKET: RawFd = 3;
/// Home says what to open as soon as it has connected.
const FIRST_WORD: Duration = Duration::from_secs(5);

pub struct Control {
    listener: UnixListener,
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    home: Option<UnixStream>,
    report: Report,
}

impl Inner {
    fn tell(&mut self) {
        // Home is gone, or going. Its next start asks again.
        if self.home.as_ref().is_some_and(|home| say(home, &self.report).is_err()) {
            self.home = None;
        }
    }
}

/// Takes over the socket systemd opened. Two programs do so in turn, the second with what
/// the first left (`keep`), so systemd's own note of whom it is for (`LISTEN_PID`) can't be
/// asked.
pub fn socket() -> UnixListener {
    if std::env::var("LISTEN_FDS").as_deref() != Ok("1") {
        panic!("a session is started by systemd, through its socket (see ui/README.md)");
    }
    take(SOCKET).into()
}

/// Makes a descriptor this program's own, and keeps it from the programs it starts.
pub fn take(number: RawFd) -> OwnedFd {
    // SAFETY: the two callers name descriptors that were handed to this program for this,
    // and each is taken once, before any thread starts.
    let fd = unsafe { OwnedFd::from_raw_fd(number) };
    fcntl_setfd(&fd, FdFlags::CLOEXEC).unwrap_or_else(|e| panic!("descriptor {number} was not handed over: {e}"));
    fd
}

/// Leaves a descriptor open for the program that takes this one's place.
pub fn keep(fd: impl AsFd) {
    fcntl_setfd(fd, FdFlags::empty()).expect("an open descriptor can be kept");
}

/// Waits for Home to connect and say what to open. `None` when there is nothing to open.
pub fn first_order(listener: &UnixListener) -> std::io::Result<Option<(UnixStream, Open)>> {
    let (home, _) = listener.accept()?;
    home.set_read_timeout(Some(FIRST_WORD))?;
    // Byte by byte, because what comes after it is for another reader.
    let mut line = Vec::new();
    for byte in (&home).bytes() {
        match byte? {
            b'\n' => break,
            byte => line.push(byte),
        }
    }
    home.set_read_timeout(None)?;
    match serde_json::from_slice(&line) {
        Ok(Order::Open(open)) => Ok(Some((home, open))),
        // It took a session that had just ended for a running one.
        Ok(_) => Ok(None),
        Err(_) if line.is_empty() => Ok(None),
        Err(e) => Err(std::io::Error::new(ErrorKind::InvalidData, e)),
    }
}

impl Control {
    /// Goes on with the Home that is connected, if any, and takes new ones. `order` gets what
    /// they say.
    pub fn start(listener: UnixListener, home: Option<UnixStream>, report: Report, order: impl Fn(Order) + Clone + Send + 'static) -> Control {
        let inner = Arc::new(Mutex::new(Inner { home: None, report }));
        if let Some(home) = home {
            listen(home, &inner, order.clone());
        }
        let accepting = listener.try_clone().expect("a socket can be duplicated");
        // Keeps the descriptor that was handed over, for `hand_over`.
        let control = Control { listener, inner: inner.clone() };
        thread::Builder::new()
            .name("control".into())
            .spawn(move || {
                let _guard = AbortOnPanic;
                loop {
                    match accepting.accept() {
                        Ok((home, _)) => listen(home, &inner, order.clone()),
                        Err(e) if e.kind() == ErrorKind::ConnectionAborted => {}
                        Err(e) => panic!("cannot listen for Home: {e}"),
                    }
                }
            })
            .expect("cannot start the control thread");
        control
    }

    pub fn report(&self, change: impl FnOnce(&mut Report)) {
        let mut inner = self.inner.lock().expect("no thread panics with it");
        let before = inner.report.clone();
        change(&mut inner.report);
        if inner.report != before {
            if inner.report.state != before.state {
                log::info!("{:?}", inner.report.state);
            }
            inner.tell();
        }
    }

    pub fn now(&self) -> Report {
        self.inner.lock().expect("no thread panics with it").report.clone()
    }

    pub fn state(&self, state: State) {
        self.report(|report| report.state = state);
    }

    /// For the program that takes this one's place: the socket, and Home's connection.
    pub fn hand_over(&self) -> Option<RawFd> {
        use std::os::fd::AsRawFd;
        let inner = self.inner.lock().expect("no thread panics with it");
        keep(&self.listener);
        inner.home.as_ref().map(|home| {
            keep(home);
            home.as_raw_fd()
        })
    }
}

impl Reports for Control {
    fn state(&self, state: &terminal::State) {
        self.report(|report| report.state = state.clone().into());
    }

    fn gone(&self) {
        self.report(|report| {
            if let Open::Terminal(login) = &mut report.open {
                login.resume = None;
            }
        });
    }
}

/// Tells this Home what is going on, and hears its orders until it is gone.
fn listen(home: UnixStream, inner: &Arc<Mutex<Inner>>, order: impl Fn(Order) + Send + 'static) {
    let from = home.try_clone().expect("a socket can be duplicated");
    {
        let mut inner = inner.lock().expect("no thread panics with it");
        inner.home = Some(home);
        inner.tell();
    }
    thread::Builder::new()
        .name("home".into())
        .spawn(move || {
            for line in BufReader::new(from).lines() {
                let Ok(line) = line else { break };
                match serde_json::from_str(&line) {
                    Ok(Order::Hello) => {}
                    Ok(said) => order(said),
                    Err(e) => log::error!("Home said {line:?}: {e}"),
                }
            }
        })
        .expect("cannot start a thread for Home");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Login;
    use crate::testing::temporary_directory;

    #[test]
    fn what_a_terminal_reports_reaches_home_as_it_reads_it() {
        let listener = UnixListener::bind(temporary_directory("control_reports").join("home")).unwrap();
        let login = Login { machine: "m".into(), name: "studio".into(), user: "ada".into(), resume: Some("s1".into()) };
        let report = Report { open: Open::Terminal(login), started: None, state: State::Connecting, unsaved: Vec::new() };
        let control = Control::start(listener, None, report, |_| {});
        let resume = || match control.now().open {
            Open::Terminal(login) => login.resume,
            Open::Rebase => unreachable!("it was opened as a terminal"),
        };

        Reports::state(&control, &terminal::State::Reconnecting { since: 7, why: "down".into() });
        assert_eq!(control.now().state, State::Reconnecting { since: 7, why: "down".into() });
        assert_eq!(resume().as_deref(), Some("s1"));
        control.gone();
        assert_eq!(resume(), None);
        assert_eq!(control.now().state, State::Reconnecting { since: 7, why: "down".into() });
    }
}
