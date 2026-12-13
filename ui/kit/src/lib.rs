//! What Sunday's programs have in common: how they look, how they talk to the server, and who
//! is signed in. Home and the terminals (sunday-ui) are built with it, and so is Rebase.

pub mod account;
pub mod console;
pub mod environment;
pub mod icons;
pub mod link;
pub mod server;
pub mod style;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod threads;
pub mod widgets;
