//! The terminals that a program will go back to, such as those in Rebase's tabs. Others on
//! this device leave them alone, also while that program doesn't run.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

/// In the state directory. Only one program writes it.
const FILE: &str = "kept-terminals.json";

/// Says which terminals those are now, by their session ids.
pub fn keep(directory: &Path, sessions: &BTreeSet<String>) -> Result<(), String> {
    let path = directory.join(FILE);
    let temporary = directory.join(format!("{FILE}.new"));
    let json = serde_json::to_vec(sessions).expect("names are JSON");
    fs::write(&temporary, json).and_then(|()| fs::rename(&temporary, &path)).map_err(|e| format!("cannot save {}: {e}", path.display()))
}

pub fn kept(directory: &Path) -> Result<BTreeSet<String>, String> {
    let path = directory.join(FILE);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{} is damaged: {e}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_program_reads_what_was_kept() {
        let directory = crate::testing::temporary_directory("kept");
        assert_eq!(kept(&directory), Ok(BTreeSet::new()));
        let sessions = BTreeSet::from(["a".to_owned(), "b".to_owned()]);
        keep(&directory, &sessions).unwrap();
        assert_eq!(kept(&directory), Ok(sessions));
        fs::write(directory.join(FILE), "[").unwrap();
        assert!(kept(&directory).unwrap_err().contains("is damaged"));
    }
}
