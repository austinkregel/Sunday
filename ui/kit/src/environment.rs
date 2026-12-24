//! How a program of Sunday's is told where it runs. Nothing has a default: a program that
//! guesses would talk to the wrong server, or draw at the wrong size.
//!
//! The server is the one exception to "told": an image can name it (`SUNDAY_SERVER_URL`, from
//! `/etc/sunday/server.env`), and otherwise Home asks for it once and keeps it in the state
//! directory. What the image names wins (docs/decisions.md D33).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::account::{Access, Account, DAMAGED};
use crate::files;
use crate::server::Server;

const SCALE_VAR: &str = "SUNDAY_UI_SCALE";
const SERVER_VAR: &str = "SUNDAY_SERVER_URL";
const STATE_VAR: &str = "STATE_DIRECTORY";

pub fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|e| panic!("{name} must be set: {e}"))
}

/// The file in the state directory with the address that was given on the device.
const SERVER_FILE: &str = "server";

/// Where the server's address comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The image names it, and it can't be changed on the device.
    Image,
    /// It was asked for on the device.
    Device,
}

/// The server that is set, if one is. `Err` for a kept address that can't be used, with why.
/// One that the image names and can't be used ends the program: nothing on the device can
/// change it.
pub fn server(state_directory: &Path) -> Result<Option<(Server, Source)>, String> {
    if let Ok(address) = std::env::var(SERVER_VAR) {
        let server = Server::parse(&address).unwrap_or_else(|e| panic!("{SERVER_VAR}: {e}"));
        return Ok(Some((server, Source::Image)));
    }
    let path = state_directory.join(SERVER_FILE);
    match fs::read_to_string(&path) {
        Ok(address) => Server::parse(address.trim_end()).map(|server| Some((server, Source::Device))).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    }
}

/// Keeps the address that was given on the device. Only for when the image names none.
pub fn remember_server(state_directory: &Path, server: &Server) -> std::io::Result<()> {
    assert!(std::env::var_os(SERVER_VAR).is_none(), "the image names the server");
    files::replace(state_directory, SERVER_FILE, format!("{}\n", server.origin()).as_bytes())
}

pub fn state_directory() -> PathBuf {
    required(STATE_VAR).into()
}

/// The server, and where the person's sign-in is kept. For programs that start after Home has
/// a server. Ends the program if the sign-in is damaged.
pub fn access() -> Access {
    let state_directory = state_directory();
    let server = match server(&state_directory) {
        Ok(Some((server, _))) => server,
        Ok(None) => panic!("no server is set: {SERVER_VAR} isn't set, and Home hasn't asked for one yet"),
        Err(why) => panic!("{why}"),
    };
    checked(server, state_directory)
}

/// Ends the program if the sign-in that is kept for the server is damaged.
pub fn checked(server: Server, state_directory: PathBuf) -> Access {
    // Before there is a window, so that nothing is in the way of this exit status.
    if let Err(why) = Account::load(&state_directory, &server.origin()) {
        log::error!("{why}");
        std::process::exit(DAMAGED);
    }
    Access { server, state_directory }
}

/// Logical to physical pixels.
pub fn scale() -> f32 {
    let raw = match std::env::var(SCALE_VAR) {
        Ok(v) => v,
        Err(e) => panic!("{SCALE_VAR} must be set (`sunday-ui screen` works it out): {e}"),
    };
    match raw.parse::<f32>() {
        Ok(s) if s.is_finite() && s > 0.0 => s,
        _ => panic!("{SCALE_VAR}={raw:?} is not a positive number"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The image doesn't name one in the tests.
    #[test]
    fn the_server_asked_for_on_the_device_is_kept() {
        let dir = crate::testing::temporary_directory("server");
        assert!(matches!(server(&dir), Ok(None)));
        remember_server(&dir, &Server::parse("https://machines.example.com").unwrap()).unwrap();
        let (kept, source) = server(&dir).unwrap().unwrap();
        assert_eq!((kept.origin().as_str(), source), ("https://machines.example.com", Source::Device));
        fs::write(dir.join(SERVER_FILE), "ftp://machines.example.com\n").unwrap();
        assert!(server(&dir).unwrap_err().contains("must start with https://"));
    }
}
