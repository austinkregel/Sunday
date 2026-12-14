//! A WebSocket to compute-agent-server, as its dashboard has: messages with a name and
//! JSON data, both ways. One thread owns it and waits in `next`; others wake that thread
//! through its `Mailbox`.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustls::pki_types::ServerName;
use rustls::{ClientConnection, StreamOwned};
use serde::Deserialize;
use serde_json::value::RawValue;
use tungstenite::client::{IntoClientRequest, client};
use tungstenite::http::StatusCode;
use tungstenite::http::header::{COOKIE, USER_AGENT};
use tungstenite::{Error, HandshakeError, Message, WebSocket};

use crate::server::{SESSION_COOKIE, Server, tls, user_agent};

/// The most time to take over one address, and then over each answer until the connection
/// is there.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// After this much silence the server is asked whether it is still there, and after that
/// much it isn't.
const ASK_AFTER: Duration = Duration::from_secs(10);
const LOST_AFTER: Duration = Duration::from_secs(25);
/// How long the server has to hear a goodbye.
const CLOSE_WITHIN: Duration = Duration::from_millis(500);

#[derive(Debug, PartialEq, Eq)]
pub enum ConnectError {
    /// The server no longer takes the cookie.
    SignedOut,
    Failed(String),
}

pub struct Link {
    socket: WebSocket<Stream>,
    heard: Instant,
    asked: Instant,
}

/// What ended a wait.
#[derive(Debug)]
pub enum Next {
    Said(Said),
    /// There is something in the mailbox.
    Woken,
    /// The time is over.
    Time,
}

/// A message from the server.
#[derive(Debug, Deserialize)]
pub struct Said {
    pub event: String,
    data: Box<RawValue>,
}

impl Said {
    pub fn read<'a, T: Deserialize<'a>>(&'a self) -> Result<T, String> {
        serde_json::from_str(self.data.get()).map_err(|e| format!("the server's {} can't be read: {e}", self.event))
    }
}

enum Stream {
    /// Only ever to this same device (`server::is_secure`).
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Plain(tcp) => tcp,
            Stream::Tls(tls) => &tls.sock,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(tcp) => tcp.read(buf),
            Stream::Tls(tls) => tls.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(tcp) => tcp.write(buf),
            Stream::Tls(tls) => tls.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(tcp) => tcp.flush(),
            Stream::Tls(tls) => tls.flush(),
        }
    }
}

fn dial(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::new(ErrorKind::NotFound, format!("{host} has no address"));
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(tcp) => return Ok(tcp),
            Err(e) => last = e,
        }
    }
    Err(last)
}

impl Link {
    pub fn connect(server: &Server, cookie: &str) -> Result<Link, ConnectError> {
        let failed = |e: &dyn std::fmt::Display| ConnectError::Failed(e.to_string());
        let mut url = server.at("/ws/dashboard");
        let secure = url.scheme() == "https";
        let port = url.port_or_known_default().expect("http and https have one");
        url.set_scheme(if secure { "wss" } else { "ws" }).expect("schemes of the same kind");

        // An IPv6 address has brackets in a URL only.
        let host = server.host().trim_matches(['[', ']']);
        let tcp = dial(host, port).map_err(|e| failed(&e))?;
        let ready = || -> io::Result<()> {
            tcp.set_nodelay(true)?;
            tcp.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
            tcp.set_write_timeout(Some(HANDSHAKE_TIMEOUT))
        };
        ready().map_err(|e| failed(&e))?;
        let stream = if secure {
            let name = ServerName::try_from(host.to_owned()).map_err(|e| failed(&e))?;
            let connection = ClientConnection::new(Arc::new(tls()), name).map_err(|e| failed(&e))?;
            Stream::Tls(Box::new(StreamOwned::new(connection, tcp)))
        } else {
            Stream::Plain(tcp)
        };

        let mut request = url.as_str().into_client_request().map_err(|e| failed(&e))?;
        let headers = request.headers_mut();
        headers.insert(COOKIE, format!("{SESSION_COOKIE}={cookie}").parse().map_err(|e| failed(&e))?);
        headers.insert(USER_AGENT, user_agent().parse().expect("plain words"));
        let (socket, _) = client(request, stream).map_err(|e| match e {
            HandshakeError::Failure(Error::Http(answer)) if answer.status() == StatusCode::UNAUTHORIZED => ConnectError::SignedOut,
            HandshakeError::Failure(Error::Http(answer)) => failed(&format!("the server answered {}", answer.status())),
            HandshakeError::Failure(e) => failed(&e),
            HandshakeError::Interrupted(_) => failed(&"the server took too long to answer"),
        })?;
        socket.get_ref().tcp().set_nonblocking(true).map_err(|e| failed(&e))?;
        let now = Instant::now();
        Ok(Link { socket, heard: now, asked: now })
    }

    /// Sends now what the connection takes, and the rest during `next`.
    pub fn send(&mut self, event: &str, data: serde_json::Value) -> Result<(), String> {
        let text = serde_json::json!({ "event": event, "data": data }).to_string();
        self.write(Message::text(text))
    }

    fn write(&mut self, message: Message) -> Result<(), String> {
        unless_waiting(self.socket.write(message))?;
        self.flush().map(|_| ())
    }

    /// Whether everything is on its way.
    fn flush(&mut self) -> Result<bool, String> {
        unless_waiting(self.socket.flush()).map(|done| done.is_some())
    }

    /// Says goodbye, and waits until the server has heard that and all before it. Just letting
    /// go of a connection can lose what was sent last.
    pub fn close(mut self) {
        let until = Instant::now() + CLOSE_WITHIN;
        let (_, nobody) = mailbox::<()>();
        if unless_waiting(self.socket.close(None)).is_ok() {
            while matches!(self.next(&nobody, Some(until)), Ok(Next::Said(_))) {}
        }
    }

    /// Waits for the server to say something, for something in the mailbox, or for the time.
    /// An error means that the connection is lost.
    pub fn next<T>(&mut self, mailbox: &Mailbox<T>, until: Option<Instant>) -> Result<Next, String> {
        Ok(self.step(mailbox, until, false)?.expect("it wasn't asked about room"))
    }

    /// For someone with much to send, who does that piece by piece so that other things can go in
    /// between. `None` means that the connection has taken everything, and there is room for the
    /// next piece. It doesn't look into the mailbox then.
    pub fn next_or_room<T>(&mut self, mailbox: &Mailbox<T>, until: Option<Instant>) -> Result<Option<Next>, String> {
        self.step(mailbox, until, true)
    }

    fn step<T>(&mut self, mailbox: &Mailbox<T>, until: Option<Instant>, for_room: bool) -> Result<Option<Next>, String> {
        loop {
            if let Some(message) = unless_waiting(self.socket.read())? {
                self.heard = Instant::now();
                if let Message::Text(text) = message {
                    let said = serde_json::from_str(&text).map_err(|e| format!("the server's message can't be read: {e}"))?;
                    return Ok(Some(Next::Said(said)));
                }
                continue;
            }
            let now = Instant::now();
            if now - self.heard >= LOST_AFTER {
                return Err("the server stopped answering".to_owned());
            }
            if until.is_some_and(|until| now >= until) {
                return Ok(Some(Next::Time));
            }
            let ask_at = self.heard.max(self.asked) + ASK_AFTER;
            if now >= ask_at {
                self.asked = now;
                self.write(Message::Ping(Default::default()))?;
                continue;
            }
            let wake_at = ask_at.min(self.heard + LOST_AFTER).min(until.unwrap_or(ask_at));
            let mut events = PollFlags::IN;
            if !self.flush()? {
                events |= PollFlags::OUT;
            } else if for_room {
                return Ok(None);
            }
            let tcp = self.socket.get_ref().tcp().as_fd();
            if wait(&mut [PollFd::from_borrowed_fd(mailbox.bell.as_fd(), PollFlags::IN), PollFd::from_borrowed_fd(tcp, events)], Some(wake_at))[0] {
                return Ok(Some(Next::Woken));
            }
        }
    }
}

/// `None` when the connection has nothing to give, or no room, right now.
fn unless_waiting<T>(result: tungstenite::Result<T>) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(None),
        Err(Error::ConnectionClosed | Error::AlreadyClosed) => Err("the server closed the connection".to_owned()),
        Err(e) => Err(e.to_string()),
    }
}

/// Waits until one of them is ready, and says which are.
fn wait<const N: usize>(on: &mut [PollFd<'_>; N], until: Option<Instant>) -> [bool; N] {
    let time = until.map(|until| {
        let left = until.saturating_duration_since(Instant::now());
        Timespec { tv_sec: left.as_secs() as i64, tv_nsec: i64::from(left.subsec_nanos()) }
    });
    match poll(on, time.as_ref()) {
        Ok(_) => std::array::from_fn(|i| !on[i].revents().is_empty()),
        Err(rustix::io::Errno::INTR) => [false; N],
        Err(e) => panic!("cannot wait for the network: {e}"),
    }
}

/// Where other threads leave things for the one that waits in `Link::next`.
pub struct Mailbox<T> {
    letters: mpsc::Receiver<T>,
    bell: UnixStream,
}

#[derive(Debug)]
pub struct Sender<T> {
    letters: mpsc::Sender<T>,
    bell: Arc<UnixStream>,
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Sender { letters: self.letters.clone(), bell: self.bell.clone() }
    }
}

pub fn mailbox<T>() -> (Sender<T>, Mailbox<T>) {
    let (sender, letters) = mpsc::channel();
    let (ring, bell) = UnixStream::pair().expect("cannot make a pair of sockets");
    for end in [&ring, &bell] {
        end.set_nonblocking(true).expect("a socket can be non-blocking");
    }
    (Sender { letters: sender, bell: Arc::new(ring) }, Mailbox { letters, bell })
}

impl<T> Sender<T> {
    /// Does nothing once the other side is gone.
    pub fn send(&self, letter: T) {
        if self.letters.send(letter).is_ok() {
            // When it has no room, it has rung often enough.
            let _ = (&*self.bell).write(&[1]);
        }
    }
}

impl<T> Mailbox<T> {
    /// Takes one letter, without waiting.
    pub fn take(&self) -> Option<T> {
        self.letters.try_recv().ok().or_else(|| {
            // It rings until there is nothing left. One more look, for what came just before
            // it was silenced.
            let mut rung = [0; 64];
            while matches!((&self.bell).read(&mut rung), Ok(n) if n == rung.len()) {}
            self.letters.try_recv().ok()
        })
    }

    /// Waits for something to take, until the time.
    pub fn wait(&self, until: Instant) -> Option<T> {
        loop {
            if let Some(letter) = self.take() {
                return Some(letter);
            }
            if Instant::now() >= until {
                return None;
            }
            wait(&mut [PollFd::from_borrowed_fd(self.bell.as_fd(), PollFlags::IN)], Some(until));
        }
    }
}
