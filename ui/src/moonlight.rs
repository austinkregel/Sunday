//! Moonlight (moonlight-embedded, package/moonlight-embedded): pairing with Sunshine on a
//! machine, what it offers to stream, and the stream itself (docs/decisions.md D37, D38).
//!
//! Three of its ways are worked around. The PIN it makes comes from `random()`, which nothing
//! in it seeds, so it would be the same on every device: Sunday makes the PIN. And `pair`
//! ends with status 0 when it fails, so whether it worked is asked with `list` afterwards,
//! which ends with an error unless the device is paired (src/main.c in 2.7.1). And a pairing
//! that is stopped is still waited for by Sunshine, which then takes no other from the same
//! client: `withdraw` ends it there.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use sunday_kit::files;
use sunday_kit::server::Sunshine;
use ureq::Agent;

pub const PROGRAM: &str = "moonlight";
/// The machines this person's keys are paired with, as the server knows them.
const PAIRED: &str = "paired.json";
/// Nothing in moonlight limits how long it waits for an answer.
pub const ANSWERS_WITHIN: Duration = Duration::from_secs(15);
/// The name moonlight gives itself. It reads one from uniqueid.dat, but compares the result of
/// `fread` with the wrong number, and so always uses this one (libgamestream/client.c in 2.7.1).
const CLIENT: &str = "0123456789ABCDEF";
/// Sunshine answers this one at once.
const WITHDRAWS_WITHIN: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(50);
/// The stream as the person chose it (2026-12-15): 1920x1080 at 60 frames a second.
const STREAM: [&str; 3] = ["-1080", "-fps", "60"];

/// The keys of one person. Sunshine pairs with the key, so somebody else who signs in here has
/// to pair again. The name is the email's hash, not the email.
pub fn keys(state_directory: &Path, email: &str) -> PathBuf {
    let hash = Sha256::digest(email.as_bytes());
    let name: String = hash[..16].iter().map(|byte| format!("{byte:02x}")).collect();
    state_directory.join("moonlight").join(name)
}

/// Four digits, each as likely as the others, from the kernel.
pub fn pin() -> String {
    loop {
        let mut bytes = [0u8; 2];
        rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty()).expect("the kernel gives random bytes");
        let number = u16::from_le_bytes(bytes);
        // 60000 is the largest multiple of 10000 that fits; above it, some PINs would be likelier.
        if number < 60000 {
            return format!("{:04}", number % 10000);
        }
    }
}

/// Moonlight for one machine, with one person's keys.
#[derive(Debug, Clone)]
pub struct Moonlight {
    pub program: PathBuf,
    pub keys: PathBuf,
    pub sunshine: Sunshine,
}

impl Moonlight {
    pub fn new(keys: PathBuf, sunshine: Sunshine) -> Moonlight {
        Moonlight { program: PROGRAM.into(), keys, sunshine }
    }

    /// The arguments after the program's name.
    fn args(&self, action: &str, options: &[&str]) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![action.into()];
        args.extend(options.iter().map(OsString::from));
        args.extend(["-keydir".into(), self.keys.clone().into_os_string()]);
        args.extend([self.sunshine.address.as_str(), "-port", &self.sunshine.port.to_string()].map(OsString::from));
        args
    }

    fn command(&self, action: &str, options: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command.args(self.args(action, options)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command
    }

    /// Starts pairing. It waits until the PIN is typed into Sunshine, however long that takes;
    /// `paired` says how it went.
    pub fn pair(&self, pin: &str) -> std::io::Result<Child> {
        self.command("pair", &["-pin", pin]).spawn()
    }

    /// Ends a pairing that Sunshine still waits for, if there is one: from one that was stopped,
    /// or from before the device was started again. Sunshine since 2026.9 refuses another one
    /// for 5 minutes otherwise. It gives up the one it has when it is asked to go on with it
    /// without being told how. Older ones say that they don't understand, and take the next
    /// pairing in place of the last.
    pub fn withdraw(&self) -> Result<(), String> {
        let url = format!("http://{}:{}/pair?uniqueid={CLIENT}", self.sunshine.address, self.sunshine.port);
        let config = Agent::config_builder().timeout_global(Some(WITHDRAWS_WITHIN)).http_status_as_error(false);
        let answer = Agent::new_with_config(config.build()).get(&url).call();
        answer.map(drop).map_err(|e| format!("Sunshine doesn't answer: {e}"))
    }

    /// The names of what it offers to stream. Also the proof that this device is paired.
    pub fn apps(&self) -> Result<Vec<String>, String> {
        let child = self.command("list", &[]).spawn().map_err(|e| format!("Sunday can't start {}: {e}", self.program.display()))?;
        let ended = ended(child, Some(ANSWERS_WITHIN))?;
        ended.failure()?;
        apps(&ended.stdout)
    }

    /// The arguments of the stream of an app, for after the program's name.
    pub fn stream(&self, app: &str) -> Vec<OsString> {
        let mut options = STREAM.to_vec();
        options.extend(["-app", app]);
        self.args("stream", &options)
    }
}

/// What a run of it left.
#[derive(Debug)]
pub struct Ended {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

impl Ended {
    /// What it said went wrong. It also ends with status 0 after some failures, and says so
    /// only on its error output.
    pub fn failure(&self) -> Result<(), String> {
        let said = self.stderr.trim();
        match (self.status.success(), said.is_empty()) {
            (true, true) => Ok(()),
            (_, false) => Err(said.to_owned()),
            (false, true) => Err(format!("moonlight ended with {}", self.status)),
        }
    }
}

/// Waits for it to end, within `within` if that is given, and collects what it wrote.
pub fn ended(mut child: Child, within: Option<Duration>) -> Result<Ended, String> {
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let mut pipe = pipe.expect("both outputs are piped");
        thread::spawn(move || {
            let mut text = Vec::new();
            pipe.read_to_end(&mut text).map(|_| String::from_utf8_lossy(&text).into_owned())
        })
    };
    let stdout = read(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let stderr = read(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("Sunday can't wait for moonlight: {e}"))? {
            break status;
        }
        if within.is_some_and(|within| began.elapsed() >= within) {
            // It is ours, and still there until it is waited for.
            child.kill().expect("a child that hasn't been waited for can be killed");
            child.wait().expect("and then waited for");
            let seconds = within.expect("checked").as_secs();
            return Err(format!("Sunshine didn't answer within {seconds} seconds"));
        }
        thread::sleep(LOOK_AGAIN);
    };
    let collect = |reader: thread::JoinHandle<std::io::Result<String>>| {
        reader.join().expect("reading doesn't panic").map_err(|e| format!("Sunday can't read what moonlight wrote: {e}"))
    };
    Ok(Ended { status, stdout: collect(stdout)?, stderr: collect(stderr)? })
}

/// `list` writes "1. Desktop", "2. Steam Big Picture" and so on, after lines of its own about
/// connecting. The numbers have to follow each other.
fn apps(stdout: &str) -> Result<Vec<String>, String> {
    let mut apps = Vec::new();
    for line in stdout.lines() {
        let Some((number, name)) = line.split_once(". ") else { continue };
        let Ok(number) = number.parse::<usize>() else { continue };
        if number != apps.len() + 1 {
            return Err(format!("moonlight listed app {number} after {} others", apps.len()));
        }
        apps.push(name.to_owned());
    }
    Ok(apps)
}

/// The machines that these keys are paired with.
pub fn paired(keys: &Path) -> Result<BTreeSet<String>, String> {
    let path = keys.join(PAIRED);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{} is damaged: {e}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(e) => Err(format!("Sunday can't read {}: {e}", path.display())),
    }
}

pub fn set_paired(keys: &Path, machine: &str, is: bool) -> Result<(), String> {
    let mut all = paired(keys)?;
    let changed = if is { all.insert(machine.to_owned()) } else { all.remove(machine) };
    if !changed {
        return Ok(());
    }
    fs::create_dir_all(keys).map_err(|e| format!("Sunday can't make {}: {e}", keys.display()))?;
    let json = serde_json::to_vec(&all).expect("names are JSON");
    files::replace(keys, PAIRED, &json).map_err(|e| format!("Sunday can't save {}: {e}", keys.join(PAIRED).display()))
}

#[cfg(test)]
pub mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    use sunday_kit::testing::temporary_directory;

    use super::*;

    /// A stand-in for Sunshine, and the first line of each request it gets.
    pub fn sunshine() -> (Sunshine, mpsc::Receiver<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (asked, requests) = mpsc::channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut lines = stream.by_ref().lines().map(Result::unwrap);
                let request = lines.next().unwrap();
                assert!(lines.any(|line| line.is_empty()), "the request ends");
                let answer = r#"<?xml version="1.0"?><root status_code="400" status_message="Invalid pairing request"><paired>0</paired></root>"#;
                write!(stream.get_mut(), "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
                if asked.send(request).is_err() {
                    return;
                }
            }
        });
        (Sunshine { address: "127.0.0.1".into(), port }, requests)
    }

    /// A stand-in for moonlight: a shell script that does what `script` says.
    ///
    /// A shell writes the script, not this process. Tests run in threads, and a
    /// child another thread forks keeps a copy of every open file until it
    /// execs; were the script open for writing here then, running it would fail
    /// with "Text file busy".
    pub fn stand_in(name: &str, script: &str) -> Moonlight {
        let dir = temporary_directory(name);
        let program = dir.join("moonlight");
        let wrote = Command::new("/bin/sh")
            .args(["-c", r#"printf '#!/bin/sh\n%s\n' "$2" > "$1" && chmod 755 "$1""#, "sh"])
            .arg(&program)
            .arg(script)
            .status()
            .unwrap();
        assert!(wrote.success(), "the shell couldn't write {}", program.display());
        let sunshine = Sunshine { address: "192.168.1.20".into(), port: 47989 };
        Moonlight { program, keys: dir.join("keys"), sunshine }
    }

    #[test]
    fn keys_are_each_persons() {
        let dir = Path::new("/var/lib/sunday-ui");
        let ada = keys(dir, "ada@example.com");
        assert_eq!(ada, keys(dir, "ada@example.com"));
        assert_ne!(ada, keys(dir, "bob@example.com"));
        assert!(ada.starts_with("/var/lib/sunday-ui/moonlight"));
        assert!(!ada.to_string_lossy().contains("ada"));
    }

    #[test]
    fn pins_are_four_digits() {
        let pins: BTreeSet<String> = (0..200).map(|_| pin()).collect();
        assert!(pins.iter().all(|pin| pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit())));
        assert!(pins.len() > 150, "they differ");
    }

    #[test]
    fn its_arguments() {
        let moonlight = Moonlight::new("/k".into(), Sunshine { address: "10.0.0.2".into(), port: 47989 });
        let args = |args: Vec<OsString>| args.into_iter().map(|a| a.into_string().unwrap()).collect::<Vec<_>>().join(" ");
        assert_eq!(args(moonlight.args("pair", &["-pin", "0042"])), "pair -pin 0042 -keydir /k 10.0.0.2 -port 47989");
        assert_eq!(args(moonlight.stream("Steam Big Picture")), "stream -1080 -fps 60 -app Steam Big Picture -keydir /k 10.0.0.2 -port 47989");
    }

    #[test]
    fn lists_what_it_offers() {
        let printed = r#"echo "Connecting to $3..."; echo "Generating certificate...done"; echo "1. Desktop"; echo "2. Steam Big Picture""#;
        let moonlight = stand_in("ml-list", printed);
        assert_eq!(moonlight.apps(), Ok(vec!["Desktop".to_owned(), "Steam Big Picture".to_owned()]));
        assert_eq!(stand_in("ml-none", "echo Connecting").apps(), Ok(vec![]));
    }

    #[test]
    fn says_why_it_cant_list() {
        let unpaired = stand_in("ml-unpaired", "echo 'You must pair with the PC first' >&2; exit 255");
        assert_eq!(unpaired.apps(), Err("You must pair with the PC first".to_owned()));
        // It ends with 0 then.
        let failed = stand_in("ml-failed", "echo 'Can'\\''t get app list' >&2");
        assert_eq!(failed.apps(), Err("Can't get app list".to_owned()));
        assert_eq!(stand_in("ml-quiet", "exit 3").apps(), Err("moonlight ended with exit status: 3".to_owned()));
        assert!(stand_in("ml-gap", "echo '1. A'; echo '3. C'").apps().is_err());
        let missing = Moonlight { program: "/nonexistent/moonlight".into(), ..stand_in("ml-missing", "") };
        assert!(missing.apps().unwrap_err().starts_with("Sunday can't start /nonexistent/moonlight"));
    }

    #[test]
    fn gives_up_on_one_that_doesnt_answer() {
        let child = stand_in("ml-slow", "exec sleep 60").command("list", &[]).spawn().unwrap();
        let began = Instant::now();
        assert!(ended(child, Some(Duration::from_millis(200))).unwrap_err().starts_with("Sunshine didn't answer within"));
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_failed_pairing_is_seen() {
        let moonlight = stand_in("ml-pair", r#"echo "Please enter the following PIN on the target PC: $3"; echo 'Failed to pair to server: wrong PIN' >&2"#);
        let ended = ended(moonlight.pair("1234").unwrap(), None).unwrap();
        assert!(ended.stdout.contains("1234"));
        assert_eq!(ended.failure(), Err("Failed to pair to server: wrong PIN".to_owned()));
    }

    #[test]
    fn withdraws_a_pairing() {
        let (sunshine, requests) = sunshine();
        let moonlight = Moonlight::new("/k".into(), sunshine);
        assert_eq!(moonlight.withdraw(), Ok(()));
        assert_eq!(requests.recv().unwrap(), "GET /pair?uniqueid=0123456789ABCDEF HTTP/1.1");
        // Nothing listens on a port that was just given back.
        let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let gone = Moonlight::new("/k".into(), Sunshine { address: "127.0.0.1".into(), port });
        assert!(gone.withdraw().unwrap_err().starts_with("Sunshine doesn't answer"));
    }

    #[test]
    fn remembers_what_is_paired() {
        let keys = temporary_directory("ml-paired").join("person");
        assert!(paired(&keys).unwrap().is_empty());
        set_paired(&keys, "studio", true).unwrap();
        set_paired(&keys, "neon", true).unwrap();
        set_paired(&keys, "neon", false).unwrap();
        assert_eq!(paired(&keys).unwrap(), BTreeSet::from(["studio".to_owned()]));
        fs::write(keys.join(PAIRED), "{").unwrap();
        assert!(paired(&keys).unwrap_err().contains("damaged"));
    }
}
