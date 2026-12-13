//! How a program of Sunday's is told where it runs. Nothing has a default: a program that
//! guesses would talk to the wrong server, or draw at the wrong size.

use std::path::PathBuf;

use crate::account::{Access, Account, DAMAGED};
use crate::server::Server;

const SCALE_VAR: &str = "SUNDAY_UI_SCALE";
const SERVER_VAR: &str = "SUNDAY_SERVER_URL";
const STATE_VAR: &str = "STATE_DIRECTORY";

pub fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|e| panic!("{name} must be set: {e}"))
}

/// The server, and where the person's sign-in is kept. Ends the program if that is damaged.
pub fn access() -> Access {
    let server = Server::parse(&required(SERVER_VAR)).unwrap_or_else(|e| panic!("{SERVER_VAR}: {e}"));
    let state_directory: PathBuf = required(STATE_VAR).into();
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
        Err(e) => panic!("{SCALE_VAR} must be set (1.5 on the Framework 13): {e}"),
    };
    match raw.parse::<f32>() {
        Ok(s) if s.is_finite() && s > 0.0 => s,
        _ => panic!("{SCALE_VAR}={raw:?} is not a positive number"),
    }
}
