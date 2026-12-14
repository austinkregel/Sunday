//! What Sunday remembers about the person between starts: their email, the server's
//! session cookie until it expires, and the account they use on each of their machines. One file in the service's state
//! directory, readable only by sunday-ui.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::server::Server;

const FILE: &str = "account.json";

/// The program's exit status when the file is damaged: sysexits' EX_DATAERR. The screen
/// that follows then offers to delete the file (package/sunday-ui/sunday-ui-stopped).
pub const DAMAGED: i32 = 65;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    email: Option<String>,
    session: Option<Session>,
    /// The account by machine, as the server knows the machine.
    #[serde(default)]
    logins: BTreeMap<String, String>,
    /// The security keys that have signed this person in here.
    #[serde(default)]
    keys: Vec<Known>,
}

/// A security key that can unlock this device without the network. Nothing in it is secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    /// What the key calls the sign-in that it was registered for.
    pub credential: Vec<u8>,
    /// Who it was registered with, and the page that asked.
    pub relying_party: String,
    pub origin: String,
    /// Its public key is one of these.
    pub public: Vec<Vec<u8>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Session {
    /// The server that issued the cookie. It is never sent to another one.
    server: String,
    cookie: String,
}

pub struct Account {
    dir: PathBuf,
    server: String,
    saved: Saved,
}

impl Account {
    /// Reads the saved account. Going on with a file that cannot be read would overwrite
    /// it, so that stops the program. A damaged one is the caller's to report.
    pub fn load(dir: &Path, server: &str) -> Result<Account, String> {
        let path = dir.join(FILE);
        let saved = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{} is damaged: {e}", path.display()))?,
            Err(e) if e.kind() == ErrorKind::NotFound => Saved::default(),
            Err(e) => panic!("cannot read {}: {e}", path.display()),
        };
        Ok(Account { dir: dir.to_owned(), server: server.to_owned(), saved })
    }

    pub fn email(&self) -> Option<&str> {
        self.saved.email.as_deref()
    }

    pub fn set_email(&mut self, email: String) {
        if self.saved.email.as_ref() != Some(&email) {
            self.saved.keys.clear();
        }
        self.saved.email = Some(email);
        self.save();
    }

    pub fn session(&self) -> Option<&str> {
        self.saved.session.as_ref().filter(|s| s.server == self.server).map(|s| s.cookie.as_str())
    }

    pub fn set_session(&mut self, cookie: Option<String>) {
        self.saved.session = cookie.map(|cookie| Session { server: self.server.clone(), cookie });
        self.save();
    }

    /// The keys that unlock the device for this person.
    pub fn keys(&self) -> &[Known] {
        &self.saved.keys
    }

    pub fn set_key(&mut self, key: Known) {
        self.saved.keys.retain(|known| known.credential != key.credential);
        self.saved.keys.push(key);
        self.save();
    }

    pub fn logins(&self) -> &BTreeMap<String, String> {
        &self.saved.logins
    }

    pub fn set_login(&mut self, machine: String, account: String) {
        self.saved.logins.insert(machine, account);
        self.save();
    }

    /// Replaces the file in one step, so a power cut leaves the old or the new one.
    fn save(&self) {
        let path = self.dir.join(FILE);
        let temporary = self.dir.join(format!("{FILE}.new"));
        let write = || -> std::io::Result<()> {
            let mut file = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary)?;
            file.write_all(&serde_json::to_vec(&self.saved)?)?;
            file.sync_all()?;
            fs::rename(&temporary, &path)?;
            File::open(&self.dir)?.sync_all()
        };
        write().unwrap_or_else(|e| panic!("cannot save {}: {e}", path.display()));
    }
}

/// Where the server is, and where the cookie for it is kept.
#[derive(Debug, Clone)]
pub struct Access {
    pub server: Server,
    pub state_directory: PathBuf,
}

/// A program has one for as long as it runs.
impl Hash for Access {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.server.origin().hash(state);
        self.state_directory.hash(state);
    }
}

impl Access {
    /// The cookie Home has now. Home renews it.
    pub fn cookie(&self) -> Option<String> {
        let account = Account::load(&self.state_directory, &self.server.origin());
        account.unwrap_or_else(|e| panic!("{e}")).session().map(str::to_owned)
    }

    /// The account that Home used last on a machine.
    pub fn login(&self, machine: &str) -> Option<String> {
        let account = Account::load(&self.state_directory, &self.server.origin());
        account.unwrap_or_else(|e| panic!("{e}")).logins().get(machine).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn remembers_email_and_session() {
        let dir = crate::testing::temporary_directory("account");
        let mut account = Account::load(&dir, "https://a.example").unwrap();
        assert_eq!((account.email(), account.session()), (None, None));
        account.set_email("person@example.com".into());
        account.set_session(Some("cookie".into()));

        let mut again = Account::load(&dir, "https://a.example").unwrap();
        assert_eq!((again.email(), again.session()), (Some("person@example.com"), Some("cookie")));
        assert_eq!(fs::metadata(dir.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);

        // A session is only ever used with the server that gave it.
        assert_eq!(Account::load(&dir, "https://b.example").unwrap().session(), None);

        again.set_session(None);
        again.set_login("a1".into(), "ada".into());
        assert_eq!(Account::load(&dir, "https://a.example").unwrap().logins()["a1"], "ada");
        assert_eq!(Account::load(&dir, "https://a.example").unwrap().session(), None);
        let access = Access { server: Server::parse("https://a.example").unwrap(), state_directory: dir };
        assert_eq!((access.login("a1").as_deref(), access.login("b2")), (Some("ada"), None));
    }

    #[test]
    fn keys_belong_to_the_person() {
        let dir = crate::testing::temporary_directory("keys");
        let mut account = Account::load(&dir, "https://a.example").unwrap();
        let key = |credential, public| Known { credential: vec![credential], relying_party: "a".into(), origin: "https://a".into(), public: vec![vec![public]] };
        account.set_email("person@example.com".into());
        account.set_key(key(1, 1));
        account.set_key(key(2, 2));
        account.set_key(key(1, 3));
        account.set_email("person@example.com".into());
        assert_eq!(Account::load(&dir, "https://a.example").unwrap().keys(), [key(2, 2), key(1, 3)]);
        account.set_email("another@example.com".into());
        assert_eq!(Account::load(&dir, "https://a.example").unwrap().keys(), []);
    }

    /// Before there were terminals.
    #[test]
    fn reads_an_older_file() {
        let dir = crate::testing::temporary_directory("older");
        fs::write(dir.join(FILE), r#"{"email":"person@example.com","session":null}"#).unwrap();
        let account = Account::load(&dir, "https://a.example").unwrap();
        assert_eq!((account.email(), account.logins().len()), (Some("person@example.com"), 0));
    }

    #[test]
    fn says_when_the_file_is_damaged() {
        let dir = crate::testing::temporary_directory("damaged");
        fs::write(dir.join(FILE), "{").unwrap();
        let Err(why) = Account::load(&dir, "https://a.example") else { panic!("it was read") };
        assert!(why.contains("account.json is damaged"), "{why}");
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), b"{", "and left alone");
    }
}
