//! Helpers shared by tests.

use std::fs;
use std::path::PathBuf;

/// A new, empty directory for one test.
pub fn temporary_directory(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sunday-ui-{}-{name}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}
