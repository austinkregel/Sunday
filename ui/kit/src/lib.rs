//! What Sunday's programs have in common: how they look, how they talk to the server, who is
//! signed in, and the terminals on machines. Home and the terminals (sunday-ui) are built with
//! it, and so is Rebase.

pub mod account;
pub mod battery;
pub mod console;
pub mod environment;
pub mod files;
pub mod icons;
pub mod link;
pub mod server;
pub mod style;
pub mod terminal;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod threads;
pub mod unsaved;
pub mod widgets;
