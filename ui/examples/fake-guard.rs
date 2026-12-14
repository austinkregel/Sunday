//! A stand-in for sunday-guard on a development display: it remembers whether the device is
//! locked, and only says what it would do besides. Never run the real one there.
//!
//!   SUNDAY_RUN=/some/directory cargo run --features software --example fake-guard [locked]
//!
//! Each line it is given stands for something that happens to the device: `lock`, `power` for
//! the power button, `fail` for something that can't be done, `awake`, `empty` when the battery
//! is, or `charger`.

use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{fs, thread};

use sunday_guard::{Ask, Say, announce_end, say, socket};

fn main() {
    let run = PathBuf::from(std::env::var_os("SUNDAY_RUN").expect("SUNDAY_RUN must be set"));
    let socket = socket(&run);
    fs::create_dir_all(socket.parent().expect("it is in a directory")).expect("cannot make the directory");
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap_or_else(|e| panic!("{}: {e}", socket.display()));
    let locked = Arc::new(Mutex::new(std::env::args().nth(1).as_deref() == Some("locked")));
    for line in listener.incoming() {
        let line = line.expect("cannot accept");
        let to = line.try_clone().expect("cannot use the socket twice");
        let tell = move |words| {
            println!("{words:?}");
            if let Err(e) = say(&to, &words) {
                println!("Home is gone: {e}");
            }
        };
        tell(Say::Locked(*locked.lock().unwrap()));
        let tell = Arc::new(tell);
        let (also, now, run) = (tell.clone(), locked.clone(), run.clone());
        thread::spawn(move || {
            for word in std::io::stdin().lines().map_while(Result::ok) {
                match word.as_str() {
                    "lock" => {
                        *now.lock().unwrap() = true;
                        also(Say::Locked(true));
                    }
                    "power" => also(Say::PowerButton),
                    "awake" => also(Say::Awake),
                    "fail" => also(Say::Failed { what: "go to sleep".into(), why: "nothing sleeps here".into() }),
                    "empty" => announce_end(&run, Some(Duration::from_secs(60))).expect("cannot say when"),
                    "charger" => announce_end(&run, None).expect("cannot say that it's over"),
                    _ => println!("lock, power, awake, fail, empty or charger, not {word:?}"),
                }
            }
        });
        for ask in BufReader::new(line).lines().map_while(Result::ok) {
            let ask: Ask = serde_json::from_str(&ask).expect("Home says what the guard knows");
            println!("{ask:?}");
            let locks = match ask {
                Ask::Lock => true,
                Ask::Unlock => false,
                _ => continue,
            };
            *locked.lock().unwrap() = locks;
            tell(Say::Locked(locks));
        }
    }
}
