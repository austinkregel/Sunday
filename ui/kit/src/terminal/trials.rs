//! `Follower`, `connect` and `start`, against a server that is a script. Each test says what the
//! server does and what it expects to be sent, one message at a time.

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc::{TryRecvError, UnboundedReceiver};
use serde_json::{Value, json};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::Response as HttpResponse;
use tungstenite::{Error, Message, WebSocket, accept_hdr};

use super::open::{Opened, Which, connect};
use super::remote::{Follower, Listed, Reports, Screen, State, Wish};
use super::{Happening, Look, Place, start};
use crate::account::{Access, Account};
use crate::link::{Mailbox, Sender, mailbox};
use crate::server::Server;
use crate::testing::temporary_directory;

const MACHINE: &str = "studio-1";
const SESSION: &str = "s1";
/// Long enough for a slow machine, and only ever spent when a test is failing.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long a message that must not come is waited for.
const QUIET: Duration = Duration::from_millis(250);

// --- the server -----------------------------------------------------------------------

/// A server that takes the connections a test asks for, one at a time.
struct Fake {
    listener: TcpListener,
}

impl Fake {
    fn bind() -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        Fake { listener }
    }

    fn server(&self) -> Server {
        // Server::parse takes http only for localhost, not for the address itself.
        Server::parse(&format!("http://localhost:{}", self.listener.local_addr().unwrap().port())).unwrap()
    }

    fn take(&self, within: Duration) -> Option<TcpStream> {
        let until = Instant::now() + within;
        loop {
            match self.listener.accept() {
                Ok((tcp, _)) => {
                    tcp.set_nonblocking(false).unwrap();
                    tcp.set_read_timeout(Some(PATIENCE)).unwrap();
                    return Some(tcp);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= until {
                        return None;
                    }
                    thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("the fake server can't accept: {e}"),
            }
        }
    }

    /// The next connection, as a WebSocket at /ws/dashboard.
    fn accept(&self) -> Peer {
        let tcp = self.take(PATIENCE).expect("nobody connected to the server");
        let mut cookie = None;
        let socket = accept_hdr(tcp, |request: &Request, response: Response| {
            assert_eq!(request.uri().path(), "/ws/dashboard");
            cookie = request.headers().get("cookie").map(|c| c.to_str().unwrap().to_owned());
            Ok(response)
        })
        .unwrap_or_else(|e| panic!("the handshake failed: {e}"));
        Peer { socket, cookie: cookie.expect("the Cookie header was sent") }
    }

    /// Answers the next connection with this status, and says which cookie it came with.
    fn refuse(&self, status: u16) -> String {
        let tcp = self.take(PATIENCE).expect("nobody connected to the server");
        let mut cookie = String::new();
        let refused = accept_hdr(tcp, |request: &Request, _: Response| {
            cookie = request.headers()["cookie"].to_str().unwrap().to_owned();
            let answer: ErrorResponse = HttpResponse::builder().status(status).body(Some("no".to_owned())).unwrap();
            Err(answer)
        });
        assert!(refused.is_err());
        cookie
    }

    fn stays_unvisited(&self, for_: Duration) {
        assert!(self.take(for_).is_none(), "something connected that should not have");
    }
}

/// One accepted connection.
struct Peer {
    socket: WebSocket<TcpStream>,
    cookie: String,
}

impl Peer {
    fn read_for(&mut self, wait: Duration) -> Option<(String, Value)> {
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
            self.socket.get_ref().set_read_timeout(Some(left)).unwrap();
            match self.socket.read() {
                Ok(Message::Text(text)) => {
                    let mut message: Value = serde_json::from_str(text.as_str()).unwrap();
                    return Some((message["event"].as_str().unwrap().to_owned(), message["data"].take()));
                }
                // Pings are answered by the library.
                Ok(_) => {}
                Err(Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return None,
                Err(e) => panic!("the client's connection broke: {e}"),
            }
        }
    }

    /// The next message the client sends, as its event and data.
    fn recv(&mut self) -> (String, Value) {
        self.read_for(PATIENCE).expect("the client sent nothing")
    }

    fn expect(&mut self, event: &str) -> Value {
        let (got, data) = self.recv();
        assert_eq!(got, event, "with {data}");
        data
    }

    fn expect_attach(&mut self, offset: u64) {
        assert_eq!(self.expect("shell_attach"), json!({ "clientId": MACHINE, "session": SESSION, "offset": offset }));
    }

    fn expect_resize(&mut self, cols: u16, rows: u16) {
        assert_eq!(self.expect("shell_resize"), json!({ "session": SESSION, "cols": cols, "rows": rows }));
    }

    fn expect_input(&mut self, text: &str) {
        assert_eq!(self.expect("shell_input"), json!({ "session": SESSION, "data": text }));
    }

    /// Nothing at all comes from the client for a while.
    fn expect_quiet(&mut self) {
        if let Some((event, data)) = self.read_for(QUIET) {
            panic!("the client sent {event} {data}");
        }
    }

    fn say(&mut self, event: &str, data: Value) {
        self.socket.send(Message::text(json!({ "event": event, "data": data }).to_string())).unwrap();
    }

    fn attached(&mut self, offset: u64, end: u64) {
        self.say("shell_attached", json!({ "session": SESSION, "user": "ada", "offset": offset, "end": end }));
    }

    fn output(&mut self, data: &str, offset: u64) {
        self.say("shell_output", json!({ "session": SESSION, "data": data, "offset": offset }));
    }

    fn detached(&mut self, reason: &str) {
        self.say("shell_detached", json!({ "session": SESSION, "reason": reason }));
    }

    fn closed(&mut self, reason: &str) {
        self.say("shell_closed", json!({ "session": SESSION, "reason": reason }));
    }

    /// What the server broadcasts when machines come and go.
    fn machines(&mut self, connected: bool) {
        let machine = |id: &str, connected| json!({ "clientId": id, "lastPong": 0, "connected": connected });
        let list = json!({ "clientIds": [machine("other", true), machine(MACHINE, connected)] });
        self.say("client_list", list);
    }
}

// --- the screen -----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Text(String, bool),
    Clear,
}

#[derive(Default)]
struct Shown {
    seen: Mutex<Vec<Seen>>,
    changed: Condvar,
    /// What the terminal answers to a text, whether or not it is old.
    answers: Mutex<Vec<(String, String)>>,
}

#[derive(Clone, Default)]
struct FakeScreen(Arc<Shown>);

impl FakeScreen {
    fn answers(&self, to: &str, with: &str) {
        self.0.answers.lock().unwrap().push((to.to_owned(), with.to_owned()));
    }

    fn push(&self, seen: Seen) {
        self.0.seen.lock().unwrap().push(seen);
        self.0.changed.notify_all();
    }

    /// Waits until there are `count` things, and gives them.
    fn seen(&self, count: usize) -> Vec<Seen> {
        let until = Instant::now() + PATIENCE;
        let mut seen = self.0.seen.lock().unwrap();
        while seen.len() < count {
            let left = until.checked_duration_since(Instant::now()).unwrap_or_else(|| panic!("the screen got {seen:?}, not {count} things"));
            seen = self.0.changed.wait_timeout(seen, left).unwrap().0;
        }
        seen.clone()
    }

    fn all(&self) -> Vec<Seen> {
        self.0.seen.lock().unwrap().clone()
    }
}

impl Screen for FakeScreen {
    fn show(&self, text: &str, old: bool) -> Vec<String> {
        self.push(Seen::Text(text.to_owned(), old));
        self.0.answers.lock().unwrap().iter().filter(|(to, _)| to == text).map(|(_, with)| with.clone()).collect()
    }

    fn clear(&self) {
        self.push(Seen::Clear);
    }

    fn settle(&self) -> (Vec<String>, Option<Instant>) {
        (Vec::new(), None)
    }
}

// --- the follower ---------------------------------------------------------------------

/// What the follower has reported.
#[derive(Default)]
struct Told {
    states: Mutex<Vec<State>>,
    changed: Condvar,
    gone: AtomicBool,
}

impl Reports for Told {
    fn state(&self, state: &State) {
        self.states.lock().unwrap().push(state.clone());
        self.changed.notify_all();
    }

    fn gone(&self) {
        self.gone.store(true, Ordering::SeqCst);
    }
}

impl Told {
    fn name(state: &State) -> &'static str {
        match state {
            State::Connecting => "connecting",
            State::Connected => "connected",
            State::Reconnecting { .. } => "reconnecting",
            State::SignedOut { .. } => "signed out",
            State::Ended { .. } => "ended",
            State::Finished => "finished",
        }
    }

    /// Waits until exactly these states have been told, in this order.
    fn until(&self, names: &[&str]) {
        let until = Instant::now() + PATIENCE;
        let mut states = self.states.lock().unwrap();
        loop {
            let got: Vec<_> = states.iter().map(Self::name).collect();
            if got == names {
                return;
            }
            let left = until.checked_duration_since(Instant::now()).unwrap_or_else(|| panic!("the states were {got:?}, not {names:?}"));
            states = self.changed.wait_timeout(states, left).unwrap().0;
        }
    }
}

fn place() -> Place {
    Place { machine: MACHINE.into(), name: "studio".into(), user: "ada".into() }
}

fn sign_in(dir: &Path, server: &Server, cookie: &str) {
    Account::load(dir, &server.origin()).unwrap().set_session(Some(cookie.to_owned()));
}

/// A follower on its own thread, with a server to talk to.
struct Rig {
    fake: Fake,
    dir: PathBuf,
    access: Arc<Access>,
    wishes: Sender<Wish>,
    screen: FakeScreen,
    told: Arc<Told>,
    done: mpsc::Receiver<State>,
}

impl Rig {
    /// `size` is known before the follower starts.
    fn start(name: &str, size: Option<(u16, u16)>) -> Rig {
        let fake = Fake::bind();
        let dir = temporary_directory(name);
        sign_in(&dir, &fake.server(), "first");
        let access = Arc::new(Access { server: fake.server(), state_directory: dir.clone() });

        let told = Arc::new(Told::default());
        let (wishes, letters) = mailbox();
        if let Some((cols, rows)) = size {
            wishes.send(Wish::Size { cols, rows });
        }
        let screen = FakeScreen::default();
        let (finish, done) = mpsc::channel();
        let (a, t, s) = (access.clone(), told.clone(), screen.clone());
        thread::spawn(move || {
            let follower = Follower::new(&a, &*t, &letters, s, &place(), SESSION.to_owned());
            let _ = finish.send(follower.run());
        });
        Rig { fake, dir, access, wishes, screen, told, done }
    }

    /// The first connection, attached at the start.
    fn attach(&self) -> Peer {
        let mut peer = self.fake.accept();
        assert_eq!(peer.cookie, "session=first");
        peer.expect_attach(0);
        peer.attached(0, 0);
        // What is typed or ordered before it has heard that it is attached is not for it.
        self.told.until(&["connected"]);
        peer
    }

    fn ends(&self) -> State {
        self.done.recv_timeout(PATIENCE).expect("the follower did not end")
    }

    /// Whether it has said that the terminal is gone for good.
    fn gone(&self) -> bool {
        self.told.gone.load(Ordering::SeqCst)
    }
}

// --- tests ----------------------------------------------------------------------------

#[test]
fn shows_old_and_new_output_apart() {
    let rig = Rig::start("old_and_new", Some((80, 24)));
    rig.screen.answers("hel", "BAD1");
    rig.screen.answers("lo", "BAD2");
    rig.screen.answers(", world", "R1");
    let mut peer = rig.fake.accept();
    assert_eq!(peer.cookie, "session=first");
    peer.expect_attach(0);

    // The first five bytes were printed before this connection.
    peer.attached(0, 5);
    peer.expect_resize(80, 24);
    rig.told.until(&["connected"]);
    peer.output("hel", 3);
    // This one spans the end: "lo" is old and ", world" is new.
    peer.output("lo, world", 12);
    peer.expect_input("R1");
    peer.output("!", 13);
    peer.expect_quiet();

    let text = |text: &str, old| Seen::Text(text.to_owned(), old);
    assert_eq!(rig.screen.seen(4), [text("hel", true), text("lo", true), text(", world", false), text("!", false)]);
}

#[test]
fn splits_inside_a_character_after_it() {
    let rig = Rig::start("inside_a_character", None);
    let mut peer = rig.fake.accept();
    peer.expect_attach(0);
    // The end, at byte 3, is in the middle of the two bytes of "é".
    peer.attached(0, 3);
    peer.output("abécd", 6);
    peer.output("!", 7);

    let text = |text: &str, old| Seen::Text(text.to_owned(), old);
    assert_eq!(rig.screen.seen(3), [text("abé", true), text("cd", false), text("!", false)]);
}

#[test]
fn goes_on_where_it_was() {
    let rig = Rig::start("goes_on", None);
    let mut peer = rig.attach();
    peer.output("abc", 3);
    rig.screen.seen(1);
    drop(peer);
    rig.told.until(&["connected", "reconnecting"]);

    // Nobody is there to take it.
    rig.wishes.send(Wish::Type("typed away".into()));

    let started = Instant::now();
    let mut peer = rig.fake.accept();
    assert!(started.elapsed() >= Duration::from_secs(1), "it waited before trying again");
    assert_eq!(peer.cookie, "session=first");
    peer.expect_attach(3);
    peer.attached(3, 3);
    rig.told.until(&["connected", "reconnecting", "connected"]);

    // The server has no idea that the screen has this, and sends it again.
    peer.output("abc", 3);
    peer.output("def", 6);
    rig.wishes.send(Wish::Type("after".into()));
    // What was typed away would have been first.
    peer.expect_input("after");
    peer.expect_quiet();

    let text = |text: &str| Seen::Text(text.to_owned(), false);
    assert_eq!(rig.screen.all(), [text("abc"), text("def")]);
}

#[test]
fn attaches_again_when_the_machine_is_back() {
    let rig = Rig::start("machine_is_back", None);
    let mut peer = rig.attach();
    peer.output("abc", 3);
    rig.told.until(&["connected"]);

    peer.detached("the agent's connection was lost");
    rig.told.until(&["connected", "reconnecting"]);
    // It isn't back yet.
    peer.machines(false);
    peer.expect_quiet();

    peer.machines(true);
    peer.expect_attach(3);
    // Asked already, and not answered: once is enough.
    peer.machines(true);
    peer.expect_quiet();
    peer.attached(3, 3);
    rig.told.until(&["connected", "reconnecting", "connected"]);

    // It was all on the one connection.
    rig.fake.stays_unvisited(Duration::from_millis(100));
    assert_eq!(rig.screen.all(), [Seen::Text("abc".into(), false)]);
}

#[test]
fn clears_and_redraws_when_the_machine_forgot_the_start() {
    let rig = Rig::start("forgot_the_start", Some((80, 24)));
    let mut peer = rig.fake.accept();
    peer.expect_attach(0);
    peer.attached(0, 0);
    peer.expect_resize(80, 24);
    peer.output("abc", 3);
    rig.screen.seen(1);

    peer.detached("the agent's connection was lost");
    peer.machines(true);
    peer.expect_attach(3);
    // It has kept nothing before byte 40.
    peer.attached(40, 40);
    // A size that is different first, so that a program that fills the screen draws again.
    peer.expect_resize(80, 23);
    peer.expect_resize(80, 24);
    peer.output("x", 41);
    peer.expect_quiet();

    assert_eq!(rig.screen.seen(3), [Seen::Text("abc".into(), false), Seen::Clear, Seen::Text("x".into(), false)]);
}

#[test]
fn waits_for_another_cookie_after_a_refusal() {
    let rig = Rig::start("another_cookie", None);
    assert_eq!(rig.fake.refuse(401), "session=first");
    rig.told.until(&["signed out"]);
    // It would only be refused again.
    rig.fake.stays_unvisited(Duration::from_millis(1500));

    sign_in(&rig.dir, &rig.access.server, "second");
    let mut peer = rig.fake.accept();
    assert_eq!(peer.cookie, "session=second");
    peer.expect_attach(0);
}

/// Types something if `typed`, then has the server close the terminal for `reason`.
fn closed_for(name: &str, typed: bool, reason: &str) -> (State, bool) {
    let rig = Rig::start(name, None);
    let mut peer = rig.attach();
    if typed {
        rig.wishes.send(Wish::Type("logout\n".into()));
        peer.expect_input("logout\n");
    }
    peer.closed(reason);
    let state = rig.ends();
    (state, rig.gone())
}

#[test]
fn ends_quietly_when_the_person_left() {
    assert_eq!(closed_for("left", true, "exit"), (State::Finished, true));
}

#[test]
fn says_who_closed_it_when_nobody_asked() {
    let ended = State::Ended { why: "studio closed it".into() };
    assert_eq!(closed_for("exit_status", false, "exit status 1"), (ended, true));
}

#[test]
fn passes_on_why_the_machine_closed_it() {
    let why = "the machine is shutting down";
    assert_eq!(closed_for("shutting_down", true, why), (State::Ended { why: why.into() }, true));
}

#[test]
fn does_not_take_back_what_was_opened_elsewhere() {
    let rig = Rig::start("elsewhere", None);
    let mut peer = rig.attach();
    peer.detached("opened elsewhere");
    assert_eq!(rig.ends(), State::Ended { why: "it was opened on another device".into() });
    // The terminal is still there, to go back to.
    assert!(!rig.gone());
    rig.fake.stays_unvisited(QUIET);
}

#[test]
fn asks_the_machine_to_end_it() {
    let rig = Rig::start("ending_it", None);
    let mut peer = rig.attach();
    rig.wishes.send(Wish::End);
    assert_eq!(peer.expect("shell_close"), json!({ "session": SESSION }));
    // The machine says when it is over.
    assert_eq!(rig.done.recv_timeout(QUIET), Err(mpsc::RecvTimeoutError::Timeout));
    peer.closed("closed");
    assert_eq!(rig.ends(), State::Finished);
    assert!(rig.gone());
}

#[test]
fn lets_go_of_it_when_closed() {
    let rig = Rig::start("letting_go", None);
    let mut peer = rig.attach();
    rig.wishes.send(Wish::LetGo);
    assert_eq!(peer.expect("shell_detach"), json!({ "session": SESSION }));
    assert_eq!(rig.ends(), State::Finished);
    assert!(!rig.gone());
}

#[test]
fn any_order_ends_it_while_away() {
    for (name, wish) in [("away_end", Wish::End), ("away_close", Wish::LetGo)] {
        let rig = Rig::start(name, None);
        drop(rig.attach());
        rig.told.until(&["connected", "reconnecting"]);
        rig.wishes.send(wish);
        // Not after the wait for the next try.
        assert_eq!(rig.done.recv_timeout(Duration::from_secs(1)), Ok(State::Finished));
        rig.fake.stays_unvisited(Duration::from_millis(100));
    }
}

// --- connect --------------------------------------------------------------------------

type Outcome = Result<Option<Opened>, String>;

/// `connect` on its own thread.
struct Connecting {
    wishes: Sender<Wish>,
    done: mpsc::Receiver<Outcome>,
}

impl Connecting {
    /// Asks for `which`, and has the server accept the connection.
    fn begin(name: &str, which: Which) -> (Connecting, Peer) {
        let fake = Fake::bind();
        let dir = temporary_directory(name);
        sign_in(&dir, &fake.server(), "first");
        let access = Access { server: fake.server(), state_directory: dir };
        let (wishes, letters): (Sender<Wish>, Mailbox<Wish>) = mailbox();
        let (finish, done) = mpsc::channel();
        thread::spawn(move || {
            let _ = finish.send(connect(&access, &place(), &which, &letters));
        });
        (Connecting { wishes, done }, fake.accept())
    }

    /// The terminal that was asked for, else the last one left open, else a new one.
    fn start(name: &str) -> (Connecting, Peer) {
        let (connecting, mut peer) = Connecting::begin(name, Which::Asked(None));
        assert_eq!(peer.expect("shell_list"), json!({ "clientId": MACHINE, "requestId": "open terminals" }));
        (connecting, peer)
    }

    fn result(&self) -> Outcome {
        self.done.recv_timeout(PATIENCE).expect("connect did not return")
    }
}

fn listing(terminals: Value) -> Value {
    json!({ "requestId": "open terminals", "terminals": terminals })
}

#[test]
fn goes_back_to_the_terminal_left_open() {
    let (connecting, mut peer) = Connecting::start("left_open");
    peer.say("shell_list_result", listing(json!([
        { "session": "other", "user": "root", "started": 9 },
        { "session": "old", "user": "ada", "started": 5 },
    ])));
    assert_eq!(peer.expect("shell_attach"), json!({ "clientId": MACHINE, "session": "old", "offset": 0 }));
    peer.say("shell_attached", json!({ "session": "old", "user": "ada", "offset": 0, "end": 0 }));
    // It lets go before the screen takes it, and says so when it is done.
    assert_eq!(peer.expect("shell_detach"), json!({ "session": "old" }));
    assert!(connecting.done.recv_timeout(QUIET).is_err(), "it did not wait for the machine");
    peer.say("shell_detached", json!({ "session": "old", "reason": "detached" }));
    let old = Listed { session: "old".into(), user: "ada".into(), started: 5 };
    assert_eq!(connecting.result(), Ok(Some(Opened { terminal: old, size: None })));
}

#[test]
fn starts_a_terminal_when_none_is_left() {
    let (connecting, mut peer) = Connecting::start("none_left");
    peer.say("shell_list_result", listing(json!([{ "session": "other", "user": "root", "started": 9 }])));
    assert_eq!(peer.expect("shell_start"), json!({ "clientId": MACHINE, "user": "ada" }));
    peer.say("shell_started", json!({ "session": "new", "clientId": MACHINE, "user": "ada" }));
    peer.say("shell_attached", json!({ "session": "new", "user": "ada", "offset": 0, "end": 0 }));
    assert_eq!(peer.expect("shell_detach"), json!({ "session": "new" }));
    peer.say("shell_detached", json!({ "session": "new", "reason": "detached" }));
    let opened = connecting.result().unwrap().expect("a terminal").terminal;
    assert_eq!((opened.session.as_str(), opened.user.as_str()), ("new", "ada"));
}

#[test]
fn closes_a_shell_that_is_not_the_accounts() {
    let (connecting, mut peer) = Connecting::start("not_the_accounts");
    peer.say("shell_list_result", listing(json!([])));
    peer.expect("shell_start");
    // An agent that doesn't know about accounts opens its own shell, as root.
    peer.say("shell_started", json!({ "session": "new", "clientId": MACHINE }));
    assert_eq!(peer.expect("shell_close"), json!({ "session": "new" }));
    let why = connecting.result().unwrap_err();
    assert!(why.contains("needs an update"), "{why}");
}

#[test]
fn gives_up_when_home_does_before_the_list() {
    let (connecting, peer) = Connecting::start("home_before_list");
    connecting.wishes.send(Wish::LetGo);
    // It just drops the connection; nothing was started, so there is nothing to close.
    assert_eq!(connecting.result(), Ok(None));
    drop(peer);
}

#[test]
fn closes_what_it_started_when_home_gives_up() {
    let (connecting, mut peer) = Connecting::start("home_after_start");
    peer.say("shell_list_result", listing(json!([])));
    peer.expect("shell_start");
    // It has asked for a terminal, and the server hasn't named it yet.
    connecting.wishes.send(Wish::End);
    peer.expect_quiet();
    peer.say("shell_started", json!({ "session": "new", "clientId": MACHINE, "user": "ada" }));
    assert_eq!(peer.expect("shell_close"), json!({ "session": "new" }));
    assert_eq!(connecting.result(), Ok(None));
}

/// Gives one the terminal it wants to go back to, and says that it has ended.
fn ended(peer: &mut Peer, session: &str) {
    assert_eq!(peer.expect("shell_attach"), json!({ "clientId": MACHINE, "session": session, "offset": 0 }));
    peer.say("shell_attached", json!({ "session": session, "user": "ada", "offset": 0, "end": 40 }));
    peer.say("shell_output", json!({ "session": session, "data": "Login timed out after 60 seconds.", "offset": 40 }));
    peer.say("shell_closed", json!({ "session": session, "reason": "exit status 1" }));
    // The server has no answer to this: it knows of no such terminal any more.
    assert_eq!(peer.expect("shell_detach"), json!({ "session": session }));
}

#[test]
fn passes_over_terminals_that_have_ended() {
    let (connecting, mut peer) = Connecting::start("have_ended");
    peer.say("shell_list_result", listing(json!([
        { "session": "older", "user": "ada", "started": 4 },
        { "session": "old", "user": "ada", "started": 5 },
    ])));
    ended(&mut peer, "old");
    ended(&mut peer, "older");
    assert_eq!(peer.expect("shell_start"), json!({ "clientId": MACHINE, "user": "ada" }));
    peer.say("shell_started", json!({ "session": "new", "clientId": MACHINE, "user": "ada" }));
    peer.say("shell_attached", json!({ "session": "new", "user": "ada", "offset": 0, "end": 0 }));
    assert_eq!(peer.expect("shell_detach"), json!({ "session": "new" }));
    peer.say("shell_detached", json!({ "session": "new", "reason": "detached" }));
    assert_eq!(connecting.result().unwrap().expect("a terminal").terminal.session, "new");
}

#[test]
fn says_why_a_login_ended_at_once() {
    let (connecting, mut peer) = Connecting::start("at_once");
    peer.say("shell_list_result", listing(json!([])));
    peer.expect("shell_start");
    peer.say("shell_started", json!({ "session": "new", "clientId": MACHINE, "user": "ada" }));
    peer.say("shell_attached", json!({ "session": "new", "user": "ada", "offset": 0, "end": 0 }));
    peer.say("shell_output", json!({ "session": "new", "data": "login: no such terminal\r\n", "offset": 25 }));
    peer.say("shell_closed", json!({ "session": "new", "reason": "exit status 1" }));
    assert_eq!(connecting.result().unwrap_err(), "studio ended the login at once: login: no such terminal");
}

#[test]
fn passes_on_that_the_machine_was_lost() {
    let (connecting, mut peer) = Connecting::start("machine_lost");
    peer.say("shell_list_result", listing(json!([])));
    peer.expect("shell_start");
    peer.say("shell_started", json!({ "session": "new", "clientId": MACHINE, "user": "ada" }));
    peer.say("shell_detached", json!({ "session": "new", "reason": "the agent's connection was lost" }));
    assert_eq!(connecting.result().unwrap_err(), "the agent's connection was lost");
}

#[test]
fn opens_a_new_terminal_without_looking_at_the_others() {
    let (connecting, mut peer) = Connecting::begin("new_one", Which::New);
    // There is no list to look through: the first thing it asks for is a new one.
    assert_eq!(peer.expect("shell_start"), json!({ "clientId": MACHINE, "user": "ada" }));
    peer.say("shell_started", json!({ "session": "new", "clientId": MACHINE, "user": "ada" }));
    peer.say("shell_attached", json!({ "session": "new", "user": "ada", "offset": 0, "end": 0 }));
    assert_eq!(peer.expect("shell_detach"), json!({ "session": "new" }));
    peer.say("shell_detached", json!({ "session": "new", "reason": "detached" }));
    assert_eq!(connecting.result().unwrap().expect("a terminal").terminal.session, "new");
}

#[test]
fn goes_back_to_the_terminal_it_is_told_to() {
    let (connecting, mut peer) = Connecting::begin("told_to", Which::This("old".into()));
    assert_eq!(peer.expect("shell_list"), json!({ "clientId": MACHINE, "requestId": "open terminals" }));
    // The one it is told to is not the last one.
    peer.say("shell_list_result", listing(json!([
        { "session": "old", "user": "ada", "started": 5 },
        { "session": "newer", "user": "ada", "started": 8 },
    ])));
    assert_eq!(peer.expect("shell_attach"), json!({ "clientId": MACHINE, "session": "old", "offset": 0 }));
    peer.say("shell_attached", json!({ "session": "old", "user": "ada", "offset": 0, "end": 0 }));
    assert_eq!(peer.expect("shell_detach"), json!({ "session": "old" }));
    peer.say("shell_detached", json!({ "session": "old", "reason": "detached" }));
    assert_eq!(connecting.result().unwrap().expect("a terminal").terminal.session, "old");
}

#[test]
fn says_that_the_terminal_it_is_told_to_open_is_gone() {
    let (connecting, mut peer) = Connecting::begin("told_to_gone", Which::This("old".into()));
    peer.expect("shell_list");
    // It starts no other in its place: that would be waited for, and not come.
    peer.say("shell_list_result", listing(json!([{ "session": "newer", "user": "ada", "started": 8 }])));
    assert_eq!(connecting.result().unwrap_err(), "the terminal on studio is gone");
}

#[test]
fn says_that_the_terminal_it_is_told_to_open_has_ended() {
    let (connecting, mut peer) = Connecting::begin("told_to_ended", Which::This("old".into()));
    peer.expect("shell_list");
    peer.say("shell_list_result", listing(json!([{ "session": "old", "user": "ada", "started": 5 }])));
    ended(&mut peer, "old");
    assert_eq!(connecting.result().unwrap_err(), "the terminal on studio is gone");
}

#[test]
fn keeps_the_size_that_was_wished_for_while_opening() {
    let (connecting, mut peer) = Connecting::start("size_meanwhile");
    peer.say("shell_list_result", listing(json!([])));
    peer.expect("shell_start");
    // Typing is not for a terminal that isn't there yet, but its size is.
    connecting.wishes.send(Wish::Type("too early".into()));
    connecting.wishes.send(Wish::Size { cols: 100, rows: 30 });
    peer.expect_quiet();
    peer.say("shell_started", json!({ "session": "new", "clientId": MACHINE, "user": "ada" }));
    peer.say("shell_attached", json!({ "session": "new", "user": "ada", "offset": 0, "end": 0 }));
    assert_eq!(peer.expect("shell_detach"), json!({ "session": "new" }));
    peer.say("shell_detached", json!({ "session": "new", "reason": "detached" }));
    assert_eq!(connecting.result().unwrap().expect("a terminal").size, Some((100, 30)));
}

// --- start ----------------------------------------------------------------------------

impl Reports for Arc<Told> {
    fn state(&self, state: &State) {
        (**self).state(state);
    }

    fn gone(&self) {
        (**self).gone();
    }
}

/// What a program is told until the terminal's thread is over.
fn until_over(happened: &mut UnboundedReceiver<Happening>) -> Vec<Happening> {
    let until = Instant::now() + PATIENCE;
    let mut all = Vec::new();
    loop {
        match happened.try_recv() {
            Ok(Happening::Over) => return all,
            Ok(happening) => all.push(happening),
            Err(TryRecvError::Closed) => panic!("the channel ended without Over, after {all:?}"),
            Err(TryRecvError::Empty) => {
                assert!(Instant::now() < until, "the thread was not over, after {all:?}");
                thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

fn states(happenings: &[Happening]) -> Vec<State> {
    happenings.iter().filter_map(|happening| if let Happening::State(state) = happening { Some(state.clone()) } else { None }).collect()
}

fn access_for(name: &str, fake: &Fake) -> Access {
    let dir = temporary_directory(name);
    sign_in(&dir, &fake.server(), "first");
    Access { server: fake.server(), state_directory: dir }
}

#[test]
fn opens_and_follows_on_a_thread_of_its_own() {
    let fake = Fake::bind();
    let told = Arc::new(Told::default());
    let (terminal, mut happened) = start(access_for("start_follows", &fake), place(), Which::New, Look::sunday(), told.clone());
    terminal.wishes.send(Wish::Size { cols: 100, rows: 30 });

    let mut peer = fake.accept();
    peer.expect("shell_start");
    peer.say("shell_started", json!({ "session": SESSION, "clientId": MACHINE, "user": "ada" }));
    peer.attached(0, 0);
    assert_eq!(peer.expect("shell_detach"), json!({ "session": SESSION }));
    peer.detached("detached");

    // The size was wished for before there was a terminal, and it is told.
    let mut peer = fake.accept();
    peer.expect_attach(0);
    peer.attached(0, 0);
    peer.expect_resize(100, 30);
    peer.output("hi", 2);
    told.until(&["connected"]);
    terminal.wishes.send(Wish::LetGo);
    assert_eq!(peer.expect("shell_detach"), json!({ "session": SESSION }));

    let happenings = until_over(&mut happened);
    assert_eq!(states(&happenings), [State::Connected, State::Finished]);
    assert!(happenings.iter().any(|happening| matches!(happening, Happening::Changed)), "{happenings:?}");
    assert_eq!(told.states.lock().unwrap().clone(), [State::Connected, State::Finished]);
    assert!(!told.gone.load(Ordering::SeqCst));
}

#[test]
fn says_that_a_terminal_could_not_be_opened() {
    let fake = Fake::bind();
    let (_terminal, mut happened) = start(access_for("start_fails", &fake), place(), Which::This("old".into()), Look::sunday(), Arc::new(Told::default()));
    let mut peer = fake.accept();
    peer.expect("shell_list");
    peer.say("shell_list_result", listing(json!([])));
    let why = "the terminal on studio is gone".to_owned();
    assert_eq!(states(&until_over(&mut happened)), [State::Ended { why }]);
}
