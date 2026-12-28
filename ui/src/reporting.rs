//! Reporting (docs/decisions.md D57): this device's battery, temperatures and use go to the
//! person's server. compute-agent sends them, as a user of its own. Home has it registered with
//! the server, with a pairing code that Home's session gets, and turns it on and off. It does so
//! over a socket that only Home's user can open, answered by `sunday-reporting`
//! (package/compute-agent/), which says what is said there.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use iced::futures::Stream;
use iced::futures::channel::mpsc::unbounded;
use sunday_kit::environment::required;

use crate::account::Access;
use crate::server::{CodeError, PairingCode, Server};
use crate::threads::AbortOnPanic;

/// Below the directory for what runs: /run on the device.
const SOCKET: &str = "sunday-reporting/home";
/// Registering asks the server, which `sunday-reporting` gives 90 seconds.
const ANSWERS_WITHIN: Duration = Duration::from_secs(120);
/// How often to look again while the row can be seen.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// How it stands, as the row in Settings says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Now {
    Off,
    /// Asked for, and not answered yet.
    SettingUp,
    /// The server knows the device by this name, and an administrator has to approve it, who sees
    /// the same check number.
    Waiting { name: String, check: String },
    /// Approved, under this name.
    On { name: String },
    /// An administrator has revoked it. Only they can take that back.
    Revoked { name: String },
    /// The server doesn't know pairing codes yet.
    OldServer,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Bring it to this: on, which registers the device if it isn't, or off.
    Set(bool),
    /// Only look how it stands.
    Look,
}

#[derive(Debug, Clone)]
pub enum Event {
    Ready(Handle),
    /// `Set(on)`, or a look while it was on, came to this.
    Seen { on: bool, now: Now },
}

#[derive(Debug, Clone)]
pub struct Handle(Sender<Command>);

impl Handle {
    fn send(&self, command: Command) {
        self.0.send(command).expect("the reporting thread runs as long as there is a handle");
    }
}

#[cfg(test)]
pub fn test_handle() -> (Handle, Receiver<Command>) {
    let (sender, receiver) = mpsc::channel();
    (Handle(sender), receiver)
}

/// The model's part.
#[derive(Debug)]
pub struct Reporting {
    /// What the person chose, or nobody has: on. Kept by main.rs.
    pub on: bool,
    now: Now,
    handle: Option<Handle>,
    /// It has been brought to `on` since the person signed in.
    begun: bool,
    looked: Option<Instant>,
}

impl Reporting {
    pub fn new(on: bool) -> Reporting {
        let now = if on { Now::SettingUp } else { Now::Off };
        Reporting { on, now, handle: None, begun: false, looked: None }
    }

    /// Turned off, it can still be `Failed`: then it may not be off.
    pub fn now(&self) -> &Now {
        &self.now
    }

    pub fn hear(&mut self, event: Event) {
        match event {
            Event::Ready(handle) => self.handle = Some(handle),
            // About something the person has changed since.
            Event::Seen { on, .. } if on != self.on => {}
            Event::Seen { now, .. } => self.now = now,
        }
    }

    /// The server has answered somebody who is signed in. Once for each sign-in and each start,
    /// so what didn't work is tried again then, and not in a loop.
    pub fn begin(&mut self) {
        if !self.begun {
            self.set();
        }
    }

    /// Somebody has to sign in again.
    pub fn signed_out(&mut self) {
        self.begun = false;
    }

    /// The server is about to change. The thread for the old one ends.
    pub fn server_gone(&mut self) {
        *self = Reporting::new(self.on);
    }

    pub fn flip(&mut self) {
        self.on = !self.on;
        self.set();
    }

    fn set(&mut self) {
        // It comes before anybody can sign in.
        let Some(handle) = &self.handle else { return };
        (self.begun, self.looked) = (true, None);
        self.now = if self.on { Now::SettingUp } else { Now::Off };
        handle.send(Command::Set(self.on));
    }

    /// The row can be seen: it follows what happens, such as the approval.
    pub fn look(&mut self, now: Instant) {
        let Some(handle) = &self.handle else { return };
        let follows = matches!(self.now, Now::Waiting { .. } | Now::On { .. } | Now::Revoked { .. });
        if self.on && follows && self.looked.is_none_or(|at| now >= at + LOOK_EVERY) {
            self.looked = Some(now);
            handle.send(Command::Look);
        }
    }
}

/// Starts the thread for one server, and returns its events. It ends with its handle.
pub fn start(setup: &Access) -> impl Stream<Item = Event> + use<> {
    let (events, stream) = unbounded();
    let setup = setup.clone();
    let socket = PathBuf::from(required("SUNDAY_RUN")).join(SOCKET);
    let (sender, commands) = mpsc::channel();
    // The screen only goes away when the program ends.
    let _ = events.unbounded_send(Event::Ready(Handle(sender)));
    thread::Builder::new()
        .name("reporting".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            follow(&commands, |command| {
                let now = match command {
                    Command::Set(on) => set(&socket, &setup.server, on, || setup.cookie()),
                    Command::Look => look(&socket, &setup.server),
                };
                let _ = events.unbounded_send(Event::Seen { on: command != Command::Set(false), now });
            });
        })
        .expect("cannot start the thread for reporting");
    stream
}

/// Does what is asked until nobody can ask any more. Of what came meanwhile, only the last `Set`
/// counts.
fn follow(commands: &Receiver<Command>, mut does: impl FnMut(Command)) {
    while let Ok(mut command) = commands.recv() {
        for next in commands.try_iter() {
            if next != Command::Look {
                command = next;
            }
        }
        does(command);
    }
}

/// What `sunday-reporting` answers.
#[derive(Debug, Default, PartialEq, Eq)]
struct Answer {
    server: Option<String>,
    name: String,
    check: String,
    state: String,
    on: bool,
    /// Why the agent doesn't run.
    agent: Option<String>,
}

impl Answer {
    fn read(text: &str) -> Result<Answer, String> {
        let mut answer = Answer::default();
        let mut whole = false;
        for line in text.lines() {
            let wrong = || format!("sunday-reporting said {line:?}, which means nothing");
            let (name, value) = line.split_once('=').ok_or_else(wrong)?;
            match name {
                "failed" => return Err(value.to_owned()),
                "server" => answer.server = Some(value.to_owned()),
                "name" => answer.name = value.to_owned(),
                "check" => answer.check = value.to_owned(),
                "state" => answer.state = value.to_owned(),
                "on" => (answer.on, whole) = (value == "yes", true),
                "agent" => answer.agent = Some(value.to_owned()),
                _ => return Err(wrong()),
            }
        }
        if whole { Ok(answer) } else { Err("sunday-reporting ended before it answered".to_owned()) }
    }

    /// Registered with this server, as far as the server has said.
    fn is_with(&self, server: &Server) -> bool {
        self.server.as_ref() == Some(&server.origin()) && self.state != "unknown"
    }

    fn now(self) -> Now {
        match (self.agent, self.state.as_str()) {
            (Some(why), _) => Now::Failed(why),
            (None, "pending") => Now::Waiting { name: self.name, check: self.check },
            (None, "approved") => Now::On { name: self.name },
            (None, "revoked") => Now::Revoked { name: self.name },
            (None, "unknown") => Now::Failed("the server doesn't know this device any more. Turn this off and on to register it again".to_owned()),
            (None, other) => Now::Failed(format!("the agent says {other:?}, which Sunday doesn't know")),
        }
    }
}

/// One request and its answer. Nothing of the request is logged: it can hold a code.
fn ask(socket: &Path, request: &str) -> Result<Answer, String> {
    let exchange = || -> io::Result<String> {
        let mut line = UnixStream::connect(socket)?;
        line.set_read_timeout(Some(ANSWERS_WITHIN))?;
        line.write_all(request.as_bytes())?;
        line.shutdown(Shutdown::Write)?;
        let mut answer = String::new();
        line.read_to_string(&mut answer)?;
        Ok(answer)
    };
    let answer = exchange().map_err(|e| format!("{}: {e}", socket.display()))?;
    Answer::read(&answer)
}

fn look(socket: &Path, server: &Server) -> Now {
    match ask(socket, "status\n") {
        Ok(answer) if answer.server.is_some() && answer.server != Some(server.origin()) => Now::Failed("this device is registered with another server".to_owned()),
        Ok(answer) if !answer.on || answer.server.is_none() => Now::Failed("it was turned off, but not here. Turn it off and on".to_owned()),
        Ok(answer) => answer.now(),
        Err(why) => failed(why),
    }
}

/// Registers the device only if this server doesn't know it, and never one that was revoked.
fn set(socket: &Path, server: &Server, on: bool, session: impl FnOnce() -> Option<String>) -> Now {
    if !on {
        return ask(socket, "off\n").map_or_else(failed, |_| Now::Off);
    }
    match ask(socket, "status\n") {
        Ok(answer) if answer.is_with(server) => {
            if answer.on {
                return answer.now();
            }
            return ask(socket, "on\n").map_or_else(failed, Answer::now);
        }
        Ok(_) => {}
        Err(why) => return failed(why),
    }
    let Some(session) = session() else { return failed("the sign-in has ended".to_owned()) };
    let code: PairingCode = match server.pairing_code(&session) {
        Ok(code) => code,
        Err(CodeError::OldServer) => {
            log::warn!("{} doesn't make pairing codes yet; it needs a newer compute-agent-server", server.host());
            return Now::OldServer;
        }
        Err(CodeError::SignedOut) => return failed("the sign-in has ended".to_owned()),
        Err(CodeError::Failed(why)) => return failed(why),
    };
    match ask(socket, &format!("pair\n{}\n{}\n", server.origin(), code.reveal())) {
        Ok(answer) => {
            log::info!("this device is registered with {} as {}", server.host(), answer.name);
            answer.now()
        }
        Err(why) => failed(why),
    }
}

fn failed(why: String) -> Now {
    log::error!("reporting: {why}");
    Now::Failed(why)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::thread::JoinHandle;

    use crate::testing::temporary_directory;

    /// `sunday-reporting`, with these answers. What it was asked comes back.
    fn answering(name: &str, answers: Vec<&'static str>) -> (PathBuf, JoinHandle<Vec<String>>) {
        let socket = temporary_directory(name).join("home");
        let listener = UnixListener::bind(&socket).unwrap();
        let asked = thread::spawn(move || {
            answers
                .into_iter()
                .map(|answer| {
                    let mut line = listener.accept().unwrap().0;
                    let mut request = String::new();
                    line.read_to_string(&mut request).unwrap();
                    line.write_all(answer.as_bytes()).unwrap();
                    request
                })
                .collect()
        });
        (socket, asked)
    }

    /// A server that answers one request with this, and tells what it was asked.
    fn server(status: &'static str, body: &'static str) -> (Server, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server::parse(&format!("http://localhost:{}", listener.local_addr().unwrap().port())).unwrap();
        let heard = thread::spawn(move || {
            let mut reader = BufReader::new(listener.accept().unwrap().0);
            let mut heard = String::new();
            while !heard.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut heard).unwrap(), 0);
            }
            let length = heard.to_lowercase().lines().find_map(|line| line.strip_prefix("content-length: ").map(|n| n.parse().unwrap())).unwrap();
            let mut sent = vec![0; length];
            reader.read_exact(&mut sent).unwrap();
            heard.push_str(&String::from_utf8(sent).unwrap());
            write!(reader.into_inner(), "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            heard
        });
        (server, heard)
    }

    fn nowhere() -> Server {
        Server::parse("https://machines.example.com").unwrap()
    }

    fn cookie() -> Option<String> {
        Some("cookie".to_owned())
    }

    fn no_session() -> Option<String> {
        panic!("the session isn't needed for this")
    }

    const PENDING: &str = "server=https://machines.example.com\nname=sunday-0a1b2c3d\ncheck=123-456\nstate=pending\non=yes\n";

    pub fn waiting() -> Now {
        Now::Waiting { name: "sunday-0a1b2c3d".into(), check: "123-456".into() }
    }

    #[test]
    fn a_new_device_is_registered_with_a_code() {
        let (server, heard) = server("201 Created", r#"{"code":"ABCDE-FGHJK","scope":"reporting","expiresAt":1}"#);
        let (socket, asked) = answering("reporting-new", vec!["on=no\n", PENDING]);
        assert_eq!(set(&socket, &server, true, cookie), waiting());
        let heard = heard.join().unwrap();
        assert!(heard.starts_with("POST /api/devices/codes HTTP/1.1"), "{heard}");
        assert!(heard.to_lowercase().contains("cookie: session=cookie\r\n"), "{heard}");
        let sent: serde_json::Value = serde_json::from_str(heard.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(sent, serde_json::json!({ "scope": "reporting" }));
        assert_eq!(asked.join().unwrap(), ["status\n".to_owned(), format!("pair\n{}\nABCDE-FGHJK\n", server.origin())]);
    }

    #[test]
    fn one_that_is_registered_needs_no_code() {
        let (socket, asked) = answering("reporting-known", vec![PENDING]);
        assert_eq!(set(&socket, &nowhere(), true, no_session), waiting());
        assert_eq!(asked.join().unwrap(), ["status\n"]);
        let off = "server=https://machines.example.com\nname=a\ncheck=1\nstate=approved\non=no\n";
        let on = "server=https://machines.example.com\nname=a\ncheck=1\nstate=approved\non=yes\n";
        let (socket, asked) = answering("reporting-again", vec![off, on]);
        assert_eq!(set(&socket, &nowhere(), true, no_session), Now::On { name: "a".into() });
        assert_eq!(asked.join().unwrap(), ["status\n", "on\n"]);
        let revoked = "server=https://machines.example.com\nname=a\ncheck=1\nstate=revoked\non=yes\n";
        let (socket, _) = answering("reporting-revoked", vec![revoked]);
        assert_eq!(set(&socket, &nowhere(), true, no_session), Now::Revoked { name: "a".into() }, "it doesn't get round that");
    }

    /// After signing in to another server, and after the device was removed on this one.
    #[test]
    fn it_registers_again_where_it_isnt_known() {
        for state in ["pending", "unknown"] {
            let (server, _) = server("201 Created", r#"{"code":"ABCDE-FGHJK"}"#);
            let origin = if state == "unknown" { server.origin() } else { nowhere().origin() };
            let known: &'static str = format!("server={origin}\nname=old\ncheck=1\nstate={state}\non=yes\n").leak();
            let (socket, asked) = answering(&format!("reporting-{state}"), vec![known, PENDING]);
            assert_eq!(set(&socket, &server, true, cookie), waiting());
            assert!(asked.join().unwrap()[1].starts_with("pair\n"));
        }
    }

    #[test]
    fn it_says_why_there_is_no_code() {
        for (status, body, now) in [
            ("404 Not Found", "", Now::OldServer),
            ("401 Unauthorized", "", Now::Failed("the sign-in has ended".into())),
            ("429 Too Many Requests", r#"{"error":"too_many_codes"}"#, Now::Failed("the server has given out too many codes; try again in 10 minutes".into())),
            ("500 Internal Server Error", "", Now::Failed("the server answered 500".into())),
        ] {
            let (server, _) = server(status, body);
            let (socket, asked) = answering("reporting-no-code", vec!["on=no\n"]);
            assert_eq!(set(&socket, &server, true, cookie), now);
            assert_eq!(asked.join().unwrap(), ["status\n"]);
        }
        let (socket, _) = answering("reporting-no-session", vec!["on=no\n"]);
        assert_eq!(set(&socket, &nowhere(), true, || None), Now::Failed("the sign-in has ended".into()));
    }

    #[test]
    fn it_says_why_it_isnt_registered() {
        let (server, _) = server("201 Created", r#"{"code":"ABCDE-FGHJK"}"#);
        let (socket, _) = answering("reporting-refused", vec!["on=no\n", "failed=the server didn't take the code\n"]);
        assert_eq!(set(&socket, &server, true, cookie), Now::Failed("the server didn't take the code".into()));
        let gone = set(Path::new("/nowhere/home"), &server, true, no_session);
        assert!(matches!(gone, Now::Failed(why) if why.starts_with("/nowhere/home: ")));
        let (socket, _) = answering("reporting-cut", vec!["server=https://a\n"]);
        assert_eq!(set(&socket, &server, true, no_session), Now::Failed("sunday-reporting ended before it answered".into()));
    }

    #[test]
    fn off_needs_no_server() {
        let (socket, asked) = answering("reporting-off", vec!["on=no\n"]);
        assert_eq!(set(&socket, &nowhere(), false, no_session), Now::Off);
        assert_eq!(asked.join().unwrap(), ["off\n"]);
    }

    #[test]
    fn a_look_changes_nothing() {
        for (answer, now) in [
            (PENDING, waiting()),
            ("server=https://machines.example.com\nname=a\ncheck=1\nstate=approved\non=yes\n", Now::On { name: "a".into() }),
            (
                "server=https://machines.example.com\nname=a\ncheck=1\nstate=approved\non=yes\nagent=the agent ended with \"exit-code\"\n",
                Now::Failed("the agent ended with \"exit-code\"".into()),
            ),
            (
                "server=https://machines.example.com\nname=a\ncheck=1\nstate=unknown\non=yes\n",
                Now::Failed("the server doesn't know this device any more. Turn this off and on to register it again".into()),
            ),
            ("on=no\n", Now::Failed("it was turned off, but not here. Turn it off and on".into())),
            ("server=https://other.example.com\nname=a\ncheck=1\nstate=pending\non=yes\n", Now::Failed("this device is registered with another server".into())),
        ] {
            let (socket, asked) = answering("reporting-look", vec![answer]);
            assert_eq!(look(&socket, &nowhere()), now);
            assert_eq!(asked.join().unwrap(), ["status\n"]);
        }
    }

    /// The device's half as it is in the image, package/compute-agent/sunday-reporting, with
    /// stand-ins for the agent and for systemctl.
    struct Script {
        dir: PathBuf,
    }

    impl Script {
        fn new(name: &str) -> Script {
            let dir = temporary_directory(name);
            for folder in ["state", "bin"] {
                fs::create_dir(dir.join(folder)).unwrap();
            }
            let script = Script { dir };
            script.agent("seed", "v0.0.63", "");
            script.program("bin/systemctl", "echo \"$*\" >> \"$TRIED/systemctl\"; [ \"$1\" != list-units ] || exec cat \"$TRIED/loaded\"; cat \"$TRIED/result\" 2>/dev/null || echo success");
            script
        }

        fn program(&self, name: &str, does: &str) {
            let path = self.dir.join(name);
            fs::write(&path, format!("#!/bin/bash\n{does}\n")).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }

        /// An agent of this version. `pairs`: what it does instead of registering.
        fn agent(&self, name: &str, version: &str, pairs: &str) {
            self.program(
                name,
                &format!(
                    r#"[ "$1" = --version ] && {{ echo "compute-agent {version} (abc) built=unknown"; exit; }}
echo "$*" >> "$TRIED/pairs"; cat >> "$TRIED/code"; {pairs}
while [ "$1" != --config ]; do shift; done
echo key > "$(dirname "$2")/identity.json"
echo '{{"clientId": "a", "state": "pending"}}' > "$(dirname "$2")/state.json"
echo '{{"clientId":"a","checkNumber":"123-456","state":"pending"}}'"#
                ),
            );
        }

        fn run(&self, word: &str) -> std::process::Command {
            let mut command = std::process::Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../package/compute-agent/sunday-reporting"));
            command.arg(word).env("STATE_DIRECTORY", self.dir.join("state")).env("SUNDAY_REPORTING_SEED", self.dir.join("seed")).env("TRIED", &self.dir);
            command.env("PATH", format!("{}:{}", self.dir.join("bin").display(), std::env::var("PATH").unwrap()));
            command
        }

        /// What it answers, and whether it says that something changed.
        fn ask(&self, request: &str) -> (Result<Answer, String>, bool) {
            let socket = self.dir.join("home");
            let _ = fs::remove_file(&socket);
            let listener = UnixListener::bind(&socket).unwrap();
            thread::scope(|scope| {
                let answered = scope.spawn(|| {
                    let line = std::os::fd::OwnedFd::from(listener.accept().unwrap().0);
                    self.run("answer").stdin(line.try_clone().unwrap()).stdout(line).status().unwrap()
                });
                let answer = ask(&socket, request);
                let code = answered.join().unwrap().code();
                assert!(matches!(code, Some(0 | 10)), "{code:?}");
                (answer, code == Some(10))
            })
        }

        fn file(&self, name: &str) -> String {
            fs::read_to_string(self.dir.join(name)).unwrap_or_default()
        }

        fn prepares(&self) -> bool {
            self.run("prepare").status().unwrap().success()
        }
    }

    const PAIR: &str = "pair\nhttps://machines.example.com\nABCDE-FGHJK\n";

    #[test]
    fn the_script_registers_and_switches() {
        let script = Script::new("script-pair");
        assert_eq!(script.ask("status\n"), (Ok(Answer::default()), false));
        assert_eq!(script.ask("on\n"), (Err("this device isn't registered".into()), false));
        let (answer, changed) = script.ask(PAIR);
        let answer = answer.unwrap();
        assert!(changed && answer.on && answer.is_with(&nowhere()), "{answer:?}");
        assert_eq!((answer.check.as_str(), answer.state.as_str()), ("123-456", "pending"));
        let digits = answer.name.strip_prefix("sunday-").unwrap();
        assert!(digits.len() == 8 && digits.chars().all(|c| c.is_ascii_hexdigit()), "{digits}");
        // The code isn't on the command line.
        assert_eq!(script.file("code"), "ABCDE-FGHJK\n");
        assert!(script.file("pairs").starts_with("pair https://machines.example.com --code-file - --name sunday-") && !script.file("pairs").contains("ABCDE"));
        let config: serde_json::Value = serde_json::from_str(&script.file("state/device/agent-config.json")).unwrap();
        assert_eq!((&config["mode"], &config["statsIntervalSec"], &config["statsIntervalBatterySec"]), (&"reporting".into(), &60.into(), &300.into()));
        assert_eq!((config["clientId"].as_str(), config["serverUrl"].as_str()), (Some(answer.name.as_str()), Some("https://machines.example.com")));

        assert!(!script.ask("on\n").1, "it is on already");
        let (off, changed) = script.ask("off\n");
        assert!(changed && !off.unwrap().on && !script.ask("status\n").0.unwrap().on);
        assert!(!script.ask("off\n").1);
        let (on, changed) = script.ask("on\n");
        assert_eq!((on.unwrap(), changed), (answer, true));
        fs::write(script.dir.join("result"), "exit-code\n").unwrap();
        assert_eq!(script.ask("status\n").0.unwrap().agent.as_deref(), Some("the agent ended with \"exit-code\""));
    }

    #[test]
    fn the_script_keeps_what_was_there_when_it_fails() {
        let script = Script::new("script-fails");
        let first = script.ask(PAIR).0.unwrap();
        for (pairs, why) in [
            (r#"echo '{"error":"bad_code","message":"x"}'; exit 3"#, "the server didn't take the code"),
            (r#"echo '{"error":"name_taken","message":"x"}'; exit 3"#, "the server refused this device (name_taken)"),
            (r#"echo '{"error":"unreachable","message":"x"}'; exit 4"#, "the agent couldn't reach the server"),
            (r#"echo '{"error":"local","message":"x"}'; exit 1"#, "the agent couldn't register this device (local)"),
            ("exit 7", "the agent couldn't register this device (exit status 7)"),
        ] {
            script.agent("state/compute-agent", "v0.0.63", pairs);
            assert_eq!(script.ask(PAIR), (Err(why.into()), false));
            assert_eq!(script.ask("status\n").0.as_ref(), Ok(&first));
        }
        for (request, why) in [
            ("pair\nftp://a\nABCDE-FGHJK\n", "that isn't the address of a server"),
            ("pair\nhttps://a\",\"mode\":\"full\nABCDE-FGHJK\n", "that isn't the address of a server"),
            ("pair\nhttps://a.example\n$(id)\n", "that isn't a pairing code"),
            ("pair\nhttps://a.example\n", "the request isn't whole"),
            ("apply\n", "that isn't a request"),
        ] {
            assert_eq!(script.ask(request), (Err(why.into()), false));
        }
        assert!(!script.dir.join("state/device.new").exists());
    }

    #[test]
    fn the_images_agent_replaces_only_an_older_or_broken_one() {
        let script = Script::new("script-seed");
        script.ask(PAIR).0.unwrap();
        let runs = || script.file("state/compute-agent");
        for (there, stays) in [("v0.0.64", true), ("v0.1.0", true), ("v0.0.100", true), ("v0.0.63", true), ("v0.0.9", false), ("v0.0.62", false), ("nonsense", false)] {
            script.agent("state/compute-agent", there, "");
            assert!(script.prepares());
            assert_eq!(runs().contains(there), stays, "{there}");
            assert!(stays || runs().contains("v0.0.63"), "{there}");
        }
        script.program("state/compute-agent", "exit 1");
        assert!(script.prepares() && runs().contains("v0.0.63"));
        fs::remove_file(script.dir.join("state/compute-agent")).unwrap();
        assert!(script.prepares() && runs().contains("v0.0.63"));
        // The configuration is this image's again.
        fs::write(script.dir.join("state/device/agent-config.json"), "{}").unwrap();
        assert!(script.prepares() && script.file("state/device/agent-config.json").contains("\"reporting\""));
        script.program("seed", "exit 1");
        assert!(!script.prepares(), "a broken image isn't passed over");
    }

    #[test]
    fn root_only_starts_the_agent_again_after_a_change() {
        let script = Script::new("script-apply");
        for status in ["0", "1"] {
            assert!(script.run("apply").env("EXIT_STATUS", status).status().unwrap().success());
        }
        assert_eq!(script.file("systemctl"), "");
        let list = "list-units --all --plain --no-legend compute-agent.service\n";
        let start = "--no-block restart compute-agent.service\n";
        // systemd refuses to reset a unit that it doesn't have in memory.
        for (loaded, does) in [("", format!("{list}{start}")), ("compute-agent.service loaded failed\n", format!("{list}reset-failed compute-agent.service\n{start}"))] {
            fs::write(script.dir.join("loaded"), loaded).unwrap();
            let _ = fs::remove_file(script.dir.join("systemctl"));
            assert!(script.run("apply").env("EXIT_STATUS", "10").status().unwrap().success());
            assert_eq!(script.file("systemctl"), does);
        }
    }

    #[test]
    fn only_the_last_choice_counts() {
        let (handle, commands) = test_handle();
        for command in [Command::Set(true), Command::Set(false), Command::Look] {
            handle.send(command);
        }
        drop(handle);
        let mut done = Vec::new();
        follow(&commands, |command| done.push(command));
        assert_eq!(done, [Command::Set(false)]);
    }

    #[test]
    fn it_begins_once_for_each_sign_in() {
        let mut reporting = Reporting::new(true);
        reporting.begin();
        let (handle, commands) = test_handle();
        reporting.hear(Event::Ready(handle));
        reporting.begin();
        reporting.begin();
        assert_eq!(commands.try_iter().collect::<Vec<_>>(), [Command::Set(true)]);
        assert_eq!(reporting.now(), &Now::SettingUp);
        reporting.hear(Event::Seen { on: true, now: Now::OldServer });
        reporting.begin();
        reporting.look(Instant::now());
        assert_eq!((commands.try_recv().is_err(), reporting.now()), (true, &Now::OldServer), "it isn't tried in a loop");
        reporting.signed_out();
        reporting.begin();
        assert_eq!(commands.try_recv(), Ok(Command::Set(true)));
    }

    #[test]
    fn it_is_followed_while_it_can_be_seen() {
        let (handle, commands) = test_handle();
        let mut reporting = Reporting::new(true);
        reporting.hear(Event::Ready(handle));
        reporting.hear(Event::Seen { on: true, now: waiting() });
        let start = Instant::now();
        for seconds in 0..=5 {
            reporting.look(start + Duration::from_secs(seconds));
        }
        assert_eq!(commands.try_iter().collect::<Vec<_>>(), [Command::Look, Command::Look]);
        reporting.flip();
        assert_eq!((commands.try_recv(), reporting.now()), (Ok(Command::Set(false)), &Now::Off));
        reporting.hear(Event::Seen { on: true, now: waiting() });
        reporting.look(start + Duration::from_secs(60));
        assert_eq!((commands.try_recv().is_err(), reporting.now()), (true, &Now::Off), "an old answer changes nothing");
        reporting.flip();
        assert_eq!((commands.try_recv(), reporting.now()), (Ok(Command::Set(true)), &Now::SettingUp));
        reporting.flip();
        reporting.hear(Event::Seen { on: false, now: Now::Failed("no socket".into()) });
        assert_eq!(reporting.now(), &Now::Failed("no socket".into()), "it may still be on");
    }
}
