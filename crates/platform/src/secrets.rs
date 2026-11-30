//! crest's secrets (API keys, plugin secrets, MCP tokens) in one encrypted
//! file, `secrets.enc` in crest's data directory, private to the user.
//!
//! Nothing is stored in the clear and nothing asks the user: the key of
//! the file is derived from the machine's identifier
//! ([`crate::machine_id`]) and the user's home directory, so the file
//! opens on this machine for this user and nowhere else (a copy, a
//! backup or a synced folder holds only ciphertext). It is not a vault:
//! a program running as the same user that knows this scheme can derive
//! the same key.
//!
//! The file: `CRESTSEC`, a version byte, a byte that says what the key
//! was derived from, a random salt, a random nonce and the
//! ChaCha20-Poly1305 ciphertext of a JSON object of name to value. The
//! key is HKDF-SHA256 of the identity with that salt; the header is
//! authenticated with the content. Every write makes a new salt and
//! nonce and replaces the file in one step, under a lock file, after
//! reading it again: the app and `crest secret` may both write.
//!
//! A file that does not open (another machine, a moved home, damage) is
//! left alone and read as empty; [`health`] tells, so crest can ask the
//! user to log in again. The next write moves it to `secrets.enc.bak`.
//!
//! The first answer for a name is kept in memory, whatever it was, and
//! later reads of that name do not reach the file: a secret another
//! process stores is seen at the next start. [`set`] and [`delete`]
//! write the file and update what is kept; when the write fails, what is
//! kept stays as it was.
//!
//! With [`SECRETS_ENV`] set to `off` the file is never touched: reads
//! find nothing and writes fail. The tests that start the whole app run
//! so, and the keys then come from the environment. [`FILE_ENV`] names
//! another file.
//!
//! The calls read and write a file, and the first one may start a
//! program (the machine's identifier): make them off the async runtime.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::SystemTime;

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, Salt};

use crate::private_file::{with_suffix, write_private_atomic};

/// Environment variable that turns the secrets file off when it is `off`.
pub const SECRETS_ENV: &str = "CREST_SECRETS";

/// The name [`SECRETS_ENV`] had while the secrets lived in the system
/// keyring; `off` there still turns the file off.
pub const LEGACY_ENV: &str = "CREST_KEYRING";

/// Environment variable with the absolute path of another secrets file.
pub const FILE_ENV: &str = "CREST_SECRETS_FILE";

/// Name of the secrets file in crest's data directory.
pub const FILE_NAME: &str = "secrets.enc";

/// The secrets file could not be used (no data directory, a file that
/// cannot be written, the store turned off). The text never holds a
/// secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretError(pub String);

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SecretError {}

/// Whether the stored secrets can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// The file opens, or there is none yet.
    Ok,
    /// There is a file and it does not open here: it was written on
    /// another machine or for another home directory, or it is damaged.
    /// Its secrets read as missing.
    Undecryptable,
    /// [`SECRETS_ENV`] is `off`.
    Off,
}

/// The secret `name`, `None` when none is stored.
///
/// # Errors
///
/// When the file cannot be read. The failure is remembered too: the
/// next read of `name` fails the same way without reading the file.
pub fn get(name: &str) -> Result<Option<String>, SecretError> {
    STORE.get(name)
}

/// Stores `value` as the secret `name`, replacing the previous one.
///
/// # Errors
///
/// When the file cannot be written.
pub fn set(name: &str, value: &str) -> Result<(), SecretError> {
    STORE.set(name, value)
}

/// Deletes the secret `name`; `false` when there was none.
///
/// # Errors
///
/// When the file cannot be written.
pub fn delete(name: &str) -> Result<bool, SecretError> {
    STORE.delete(name)
}

/// Whether the stored secrets can be read. Reads the file.
#[must_use]
pub fn health() -> Health {
    STORE.backend.health()
}

/// Where the secrets file is: [`FILE_ENV`] or [`FILE_NAME`] in crest's
/// data directory. `None` without a home directory.
#[must_use]
pub fn file_path() -> Option<PathBuf> {
    std::env::var_os(FILE_ENV)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| crate::dirs::data_dir().map(|dir| dir.join(FILE_NAME)))
}

static STORE: LazyLock<Store<FileBackend>> =
    LazyLock::new(|| Store::new(FileBackend::of_the_user()));

/// Where the secrets live.
trait Backend {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError>;
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError>;
    fn delete(&self, name: &str) -> Result<bool, SecretError>;
}

/// Whether `value`, the content of [`SECRETS_ENV`], turns the file off.
fn is_off(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim().eq_ignore_ascii_case("off"))
}

fn env_off() -> bool {
    [SECRETS_ENV, LEGACY_ENV]
        .into_iter()
        .any(|name| is_off(std::env::var(name).ok().as_deref()))
}

fn off_error() -> SecretError {
    SecretError(format!("the secrets file is off ({SECRETS_ENV}=off)"))
}

const MAGIC: &[u8; 8] = b"CRESTSEC";
const VERSION: u8 = 1;
const SALT_LEN: usize = 16;
/// The magic, the version, the key source and the salt: what the content
/// is authenticated with.
const HEADER_LEN: usize = MAGIC.len() + 2 + SALT_LEN;
const KEY_LEN: usize = 32;
/// What the key derivation is bound to.
const INFO: &[u8] = b"crest secrets v1";

/// Key source: the home directory alone (a system without a machine
/// identifier).
const FROM_HOME: u8 = 0;
/// Key source: the machine's identifier and the home directory.
const FROM_MACHINE: u8 = 1;

/// What the key is derived from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    /// The machine's identifier, when the system has one.
    machine: Option<String>,
    /// The user's home directory: it stands for the user.
    home: String,
}

impl Identity {
    /// This machine and this user.
    fn of_the_user() -> Result<Self, SecretError> {
        let machine = crate::machine_id::machine_id().map_err(SecretError)?;
        if machine.is_none() {
            tracing::warn!(
                "this system has no machine identifier: the secrets file is tied to the home directory only"
            );
        }
        let home = crate::dirs::home_dir()
            .ok_or_else(|| SecretError("there is no home directory".to_owned()))?;
        Ok(Self {
            machine,
            home: home.display().to_string(),
        })
    }

    /// The source a new file is written with.
    fn source(&self) -> u8 {
        if self.machine.is_some() {
            FROM_MACHINE
        } else {
            FROM_HOME
        }
    }

    /// The key of a file with this `source` and `salt`; `None` when the
    /// file wants a machine identifier and there is none, or the source
    /// is unknown.
    fn key(&self, source: u8, salt: &[u8]) -> Option<LessSafeKey> {
        let mut material = Vec::new();
        match (source, &self.machine) {
            (FROM_MACHINE, Some(machine)) => {
                material.extend_from_slice(machine.as_bytes());
                material.push(0);
            }
            (FROM_HOME, _) => {}
            _ => return None,
        }
        material.extend_from_slice(self.home.as_bytes());
        let mut key = [0_u8; KEY_LEN];
        Salt::new(HKDF_SHA256, salt)
            .extract(&material)
            .expand(&[INFO], HKDF_SHA256)
            .and_then(|okm| okm.fill(&mut key))
            .ok()?;
        UnboundKey::new(&CHACHA20_POLY1305, &key)
            .ok()
            .map(LessSafeKey::new)
    }
}

/// The file for `secrets`, readable with `identity`.
fn seal(secrets: &BTreeMap<String, String>, identity: &Identity) -> Result<Vec<u8>, SecretError> {
    let failed = |what: &str| SecretError(format!("cannot encrypt the secrets ({what})"));
    let mut file = Vec::with_capacity(HEADER_LEN + NONCE_LEN);
    file.extend_from_slice(MAGIC);
    file.extend_from_slice(&[VERSION, identity.source()]);
    let mut random = [0_u8; SALT_LEN + NONCE_LEN];
    aws_lc_rs::rand::fill(&mut random).map_err(|_| failed("no random bytes"))?;
    let (salt, nonce) = random.split_at(SALT_LEN);
    file.extend_from_slice(salt);
    let key = identity
        .key(identity.source(), salt)
        .ok_or_else(|| failed("no key"))?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| failed("nonce"))?;
    let mut content = serde_json::to_vec(secrets).map_err(|_| failed("JSON"))?;
    key.seal_in_place_append_tag(nonce, Aad::from(&file[..HEADER_LEN]), &mut content)
        .map_err(|_| failed("cipher"))?;
    file.extend_from_slice(&random[SALT_LEN..]);
    file.extend_from_slice(&content);
    Ok(file)
}

/// The secrets in `file`; `None` when it is not a secrets file, or not
/// one `identity` opens.
fn open(file: &[u8], identity: &Identity) -> Option<BTreeMap<String, String>> {
    let (header, rest) = file.split_at_checked(HEADER_LEN)?;
    let (nonce, content) = rest.split_at_checked(NONCE_LEN)?;
    let (magic, tail) = header.split_at(MAGIC.len());
    if magic != MAGIC || tail[0] != VERSION {
        return None;
    }
    let key = identity.key(tail[1], &tail[2..])?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut content = content.to_vec();
    let plain = key
        .open_in_place(nonce, Aad::from(header), &mut content)
        .ok()?;
    serde_json::from_slice(plain).ok()
}

/// What the file held when it was last read.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Loaded {
    /// There is no file.
    Missing,
    /// Its secrets.
    Secrets(BTreeMap<String, String>),
    /// A file that does not open.
    Unreadable,
}

/// When the file was written and how long it is: it changed when these did.
type Stamp = (Option<SystemTime>, u64);

/// Whose secrets a [`FileBackend`] keeps.
#[derive(Debug)]
enum Owner {
    /// The user's: [`file_path`], this machine, and [`SECRETS_ENV`] obeyed.
    User,
    /// A given file and identity (tests).
    #[cfg_attr(not(test), allow(dead_code))]
    Fixed(PathBuf, Identity),
}

/// The encrypted file.
#[derive(Debug)]
struct FileBackend {
    owner: Owner,
    /// The file as last read, so the first reads of several names
    /// decrypt it once.
    seen: Mutex<Option<(Stamp, Loaded)>>,
    /// Whether the last read found a file that does not open.
    unreadable: AtomicBool,
}

impl FileBackend {
    fn of_the_user() -> Self {
        Self::new(Owner::User)
    }

    fn new(owner: Owner) -> Self {
        Self {
            owner,
            seen: Mutex::new(None),
            unreadable: AtomicBool::new(false),
        }
    }

    fn off(&self) -> bool {
        matches!(self.owner, Owner::User) && env_off()
    }

    fn path(&self) -> Result<PathBuf, SecretError> {
        match &self.owner {
            Owner::User => file_path().ok_or_else(|| {
                SecretError("there is no data directory to keep the secrets in".to_owned())
            }),
            Owner::Fixed(path, _) => Ok(path.clone()),
        }
    }

    fn identity(&self) -> Result<Identity, SecretError> {
        match &self.owner {
            Owner::User => Identity::of_the_user(),
            Owner::Fixed(_, identity) => Ok(identity.clone()),
        }
    }

    /// The file's content, read again only when the file changed.
    fn load(&self, path: &Path) -> Result<Loaded, SecretError> {
        let cannot = |err: std::io::Error| {
            SecretError(format!(
                "cannot read the secrets file {}: {err}",
                path.display()
            ))
        };
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let stamp: Stamp = match std::fs::metadata(path) {
            Ok(meta) => (meta.modified().ok(), meta.len()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                *seen = None;
                self.unreadable.store(false, Ordering::Relaxed);
                return Ok(Loaded::Missing);
            }
            Err(err) => return Err(cannot(err)),
        };
        if let Some((at, loaded)) = seen.as_ref()
            && *at == stamp
        {
            return Ok(loaded.clone());
        }
        let bytes = std::fs::read(path).map_err(cannot)?;
        let loaded = match open(&bytes, &self.identity()?) {
            Some(secrets) => Loaded::Secrets(secrets),
            None => {
                tracing::warn!(path = %path.display(), "the secrets file does not open on this machine");
                Loaded::Unreadable
            }
        };
        self.unreadable
            .store(loaded == Loaded::Unreadable, Ordering::Relaxed);
        *seen = Some((stamp, loaded.clone()));
        Ok(loaded)
    }

    /// Applies `change` to the secrets and writes them when it says they
    /// changed, alone among the processes that write the file.
    fn change<T>(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, String>) -> (bool, T),
    ) -> Result<T, SecretError> {
        if self.off() {
            return Err(off_error());
        }
        let path = self.path()?;
        let cannot = |err: std::io::Error| {
            SecretError(format!(
                "cannot write the secrets file {}: {err}",
                path.display()
            ))
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(cannot)?;
        }
        // Held until the end: another crest waits here, then reads what
        // this one wrote.
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(with_suffix(&path, ".lock"))
            .map_err(cannot)?;
        lock.lock().map_err(cannot)?;
        self.forget();
        let loaded = self.load(&path)?;
        let mut secrets = match &loaded {
            Loaded::Secrets(secrets) => secrets.clone(),
            Loaded::Missing | Loaded::Unreadable => BTreeMap::new(),
        };
        let (changed, result) = change(&mut secrets);
        if changed {
            let file = seal(&secrets, &self.identity()?)?;
            if loaded == Loaded::Unreadable {
                // Kept aside: it may open again (the home came back).
                std::fs::rename(&path, with_suffix(&path, ".bak")).map_err(cannot)?;
            }
            write_private_atomic(&path, &file).map_err(cannot)?;
            self.forget();
            self.unreadable.store(false, Ordering::Relaxed);
        }
        Ok(result)
    }

    fn forget(&self) {
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn health(&self) -> Health {
        if self.off() {
            return Health::Off;
        }
        if let Ok(path) = self.path()
            && let Err(err) = self.load(&path)
        {
            tracing::debug!(error = %err, "the secrets file could not be checked");
        }
        if self.unreadable.load(Ordering::Relaxed) {
            Health::Undecryptable
        } else {
            Health::Ok
        }
    }
}

impl Backend for FileBackend {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        if self.off() {
            return Ok(None);
        }
        Ok(match self.load(&self.path()?)? {
            Loaded::Secrets(secrets) => secrets.get(name).cloned(),
            Loaded::Missing | Loaded::Unreadable => None,
        })
    }

    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        self.change(|secrets| {
            let old = secrets.insert(name.to_owned(), value.to_owned());
            (old.as_deref() != Some(value), ())
        })
    }

    fn delete(&self, name: &str) -> Result<bool, SecretError> {
        self.change(|secrets| {
            let existed = secrets.remove(name).is_some();
            (existed, existed)
        })
    }
}

/// A backend and the first answer it gave for each name.
struct Store<B> {
    backend: B,
    /// Held across the backend call, so two first reads of one name ask
    /// the file once.
    known: Mutex<HashMap<String, Result<Option<String>, SecretError>>>,
}

impl<B: Backend> Store<B> {
    fn new(backend: B) -> Self {
        Self {
            backend,
            known: Mutex::new(HashMap::new()),
        }
    }

    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(answer) = known.get(name) {
            return answer.clone();
        }
        let answer = self.backend.get(name);
        if let Err(err) = &answer {
            tracing::debug!(name, error = %err, "the secrets file could not be read");
        }
        known.insert(name.to_owned(), answer.clone());
        answer
    }

    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        match self.backend.set(name, value) {
            Ok(()) => {
                known.insert(name.to_owned(), Ok(Some(value.to_owned())));
                Ok(())
            }
            // A refused write changed nothing: what is known still holds.
            Err(err) => Err(err),
        }
    }

    fn delete(&self, name: &str) -> Result<bool, SecretError> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        match self.backend.delete(name) {
            Ok(existed) => {
                known.insert(name.to_owned(), Ok(None));
                Ok(existed)
            }
            Err(err) => Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// An in-memory store that counts its reads and can refuse them.
    #[derive(Default)]
    struct Fake {
        entries: RefCell<HashMap<String, String>>,
        reads: Cell<usize>,
        refuse: Cell<bool>,
    }

    impl Fake {
        fn with(name: &str, value: &str) -> Self {
            let fake = Self::default();
            fake.entries
                .borrow_mut()
                .insert(name.to_owned(), value.to_owned());
            fake
        }

        fn refused(&self) -> Result<(), SecretError> {
            if self.refuse.get() {
                Err(SecretError("refused".to_owned()))
            } else {
                Ok(())
            }
        }
    }

    impl Backend for Fake {
        fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
            self.reads.set(self.reads.get() + 1);
            self.refused()?;
            Ok(self.entries.borrow().get(name).cloned())
        }

        fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
            self.refused()?;
            self.entries
                .borrow_mut()
                .insert(name.to_owned(), value.to_owned());
            Ok(())
        }

        fn delete(&self, name: &str) -> Result<bool, SecretError> {
            self.refused()?;
            Ok(self.entries.borrow_mut().remove(name).is_some())
        }
    }

    #[test]
    fn only_off_turns_the_file_off() {
        assert!(is_off(Some("off")));
        assert!(is_off(Some(" OFF ")));
        assert!(!is_off(None));
        assert!(!is_off(Some("")));
        assert!(!is_off(Some("on")));
        assert!(!is_off(Some("0")));
    }

    #[test]
    fn a_name_is_read_from_the_backend_once() {
        let store = Store::new(Fake::with("KEY", "value"));
        assert_eq!(store.get("KEY"), Ok(Some("value".to_owned())));
        assert_eq!(store.get("KEY"), Ok(Some("value".to_owned())));
        assert_eq!(store.backend.reads.get(), 1);
        // Another name is another entry, with its own read.
        assert_eq!(store.get("OTHER"), Ok(None));
        assert_eq!(store.backend.reads.get(), 2);
    }

    #[test]
    fn a_missing_entry_and_a_refusal_are_remembered() {
        let store = Store::new(Fake::default());
        assert_eq!(store.get("KEY"), Ok(None));
        assert_eq!(store.get("KEY"), Ok(None));
        assert_eq!(store.backend.reads.get(), 1);

        store.backend.refuse.set(true);
        assert!(store.get("DENIED").is_err());
        store.backend.refuse.set(false);
        // Still the first answer: the backend is not read a second time.
        assert!(store.get("DENIED").is_err());
        assert_eq!(store.backend.reads.get(), 2);
    }

    #[test]
    fn set_and_delete_replace_what_is_remembered() {
        let store = Store::new(Fake::with("KEY", "old"));
        assert_eq!(store.get("KEY"), Ok(Some("old".to_owned())));

        assert_eq!(store.set("KEY", "new"), Ok(()));
        assert_eq!(store.get("KEY"), Ok(Some("new".to_owned())));

        assert_eq!(store.delete("KEY"), Ok(true));
        assert_eq!(store.get("KEY"), Ok(None));
        assert_eq!(store.delete("KEY"), Ok(false));
        // Neither the writes nor the reads after them read the backend.
        assert_eq!(store.backend.reads.get(), 1);
        assert!(store.backend.entries.borrow().is_empty());
    }

    #[test]
    fn a_stored_secret_replaces_a_remembered_refusal() {
        let store = Store::new(Fake::default());
        store.backend.refuse.set(true);
        assert!(store.get("KEY").is_err());
        store.backend.refuse.set(false);

        assert_eq!(store.set("KEY", "value"), Ok(()));
        assert_eq!(store.get("KEY"), Ok(Some("value".to_owned())));
        assert_eq!(store.backend.reads.get(), 1);
    }

    #[test]
    fn a_refused_write_keeps_what_is_remembered() {
        let store = Store::new(Fake::with("KEY", "old"));
        assert_eq!(store.get("KEY"), Ok(Some("old".to_owned())));

        store.backend.refuse.set(true);
        assert!(store.set("KEY", "new").is_err());
        assert!(store.delete("KEY").is_err());
        store.backend.refuse.set(false);

        // Still the old value, without reading the backend again.
        assert_eq!(store.get("KEY"), Ok(Some("old".to_owned())));
        assert_eq!(store.backend.reads.get(), 1);
    }

    fn identity(machine: Option<&str>) -> Identity {
        Identity {
            machine: machine.map(str::to_owned),
            home: "/home/ada".to_owned(),
        }
    }

    fn backend(path: &Path, machine: Option<&str>) -> FileBackend {
        FileBackend::new(Owner::Fixed(path.to_owned(), identity(machine)))
    }

    fn file(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("data").join(FILE_NAME)
    }

    #[test]
    fn what_one_process_stores_another_reads() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir);
        let one = backend(&path, Some("m1"));
        assert_eq!(one.get("KEY"), Ok(None));
        assert_eq!(one.health(), Health::Ok);
        assert_eq!(one.set("KEY", "sk-ant-value"), Ok(()));
        assert_eq!(one.set("plugin:jira:token", "t0ken"), Ok(()));

        let other = backend(&path, Some("m1"));
        assert_eq!(other.get("KEY"), Ok(Some("sk-ant-value".to_owned())));
        assert_eq!(other.delete("KEY"), Ok(true));
        assert_eq!(other.delete("KEY"), Ok(false));
        // The first one reads the file again: it changed.
        assert_eq!(one.get("KEY"), Ok(None));
        assert_eq!(one.get("plugin:jira:token"), Ok(Some("t0ken".to_owned())));
    }

    #[test]
    fn nothing_is_in_the_clear_and_no_two_writes_look_alike() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir);
        let store = backend(&path, Some("m1"));
        store
            .set("ANTHROPIC_API_KEY", "sk-ant-secret-value")
            .unwrap();
        let first = std::fs::read(&path).unwrap();
        for clear in [
            "ANTHROPIC_API_KEY",
            "sk-ant-secret-value",
            "/home/ada",
            "m1\0",
        ] {
            assert!(
                !first.windows(clear.len()).any(|w| w == clear.as_bytes()),
                "{clear} is in the file"
            );
        }
        assert!(first.starts_with(MAGIC));

        store.set("OTHER", "x").unwrap();
        store.delete("OTHER").unwrap();
        let second = std::fs::read(&path).unwrap();
        // The same secrets, another salt and nonce.
        assert_eq!(first.len(), second.len());
        assert_ne!(first[MAGIC.len() + 2..], second[MAGIC.len() + 2..]);
    }

    #[test]
    fn a_write_that_changes_nothing_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir);
        let store = backend(&path, Some("m1"));
        assert_eq!(store.delete("KEY"), Ok(false));
        assert!(!path.exists());
        store.set("KEY", "value").unwrap();
        let written = std::fs::read(&path).unwrap();
        store.set("KEY", "value").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), written);
    }

    #[test]
    fn a_file_of_another_machine_reads_as_empty_and_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir);
        backend(&path, Some("m1")).set("KEY", "value").unwrap();
        let theirs = std::fs::read(&path).unwrap();

        let here = backend(&path, Some("m2"));
        assert_eq!(here.get("KEY"), Ok(None));
        assert_eq!(here.health(), Health::Undecryptable);
        // Reading and a delete of nothing leave the file alone.
        assert_eq!(here.delete("KEY"), Ok(false));
        assert_eq!(std::fs::read(&path).unwrap(), theirs);

        assert_eq!(here.set("KEY", "mine"), Ok(()));
        assert_eq!(here.health(), Health::Ok);
        assert_eq!(here.get("KEY"), Ok(Some("mine".to_owned())));
        assert_eq!(std::fs::read(with_suffix(&path, ".bak")).unwrap(), theirs);
        // And the first machine still opens what was kept aside.
        assert!(open(&theirs, &identity(Some("m1"))).is_some());
    }

    #[test]
    fn another_home_does_not_open_the_file() {
        let secrets = BTreeMap::from([("KEY".to_owned(), "value".to_owned())]);
        let ada = identity(Some("m1"));
        let file = seal(&secrets, &ada).unwrap();
        assert_eq!(open(&file, &ada), Some(secrets));
        let other = Identity {
            home: "/home/grace".to_owned(),
            ..ada
        };
        assert_eq!(open(&file, &other), None);
    }

    #[test]
    fn without_a_machine_identifier_the_home_is_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir);
        backend(&path, None).set("KEY", "value").unwrap();
        assert_eq!(std::fs::read(&path).unwrap()[MAGIC.len() + 1], FROM_HOME);
        // It still opens once the machine has an identifier...
        let later = backend(&path, Some("m1"));
        assert_eq!(later.get("KEY"), Ok(Some("value".to_owned())));
        // ...and what is written then needs it.
        later.set("KEY", "new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap()[MAGIC.len() + 1], FROM_MACHINE);
        let without = backend(&path, None);
        assert_eq!(without.get("KEY"), Ok(None));
        assert_eq!(without.health(), Health::Undecryptable);
    }

    #[test]
    fn a_damaged_file_does_not_open() {
        let me = identity(Some("m1"));
        let secrets = BTreeMap::from([("KEY".to_owned(), "value".to_owned())]);
        let good = seal(&secrets, &me).unwrap();
        assert_eq!(open(&good, &me), Some(secrets));

        let altered = |at: usize| {
            let mut file = good.clone();
            file[at] ^= 1;
            file
        };
        // The magic, the version, the source, the salt, the nonce, the
        // content and the tag.
        for at in [
            0,
            8,
            9,
            10,
            HEADER_LEN,
            HEADER_LEN + NONCE_LEN,
            good.len() - 1,
        ] {
            assert_eq!(open(&altered(at), &me), None, "byte {at}");
        }
        for cut in [0, 5, HEADER_LEN, HEADER_LEN + NONCE_LEN, good.len() - 1] {
            assert_eq!(open(&good[..cut], &me), None, "cut at {cut}");
        }
        assert_eq!(open(b"{\"KEY\":\"value\"}", &me), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private_and_alone_with_its_lock() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir);
        let store = backend(&path, Some("m1"));
        store.set("A", "1").unwrap();
        store.set("B", "2").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let mut names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["secrets.enc", "secrets.enc.lock"]);
    }

    #[test]
    fn writers_at_the_same_time_lose_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir);
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let path = &path;
                scope.spawn(move || {
                    // Each its own backend, as each process has.
                    let store = backend(path, Some("m1"));
                    for n in 0..8 {
                        store.set(&format!("w{writer}-{n}"), "v").unwrap();
                    }
                });
            }
        });
        let Loaded::Secrets(secrets) = backend(&path, Some("m1")).load(&path).unwrap() else {
            panic!("the file does not open");
        };
        assert_eq!(secrets.len(), 32);
    }

    #[test]
    fn the_store_remembers_over_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir);
        let store = Store::new(backend(&path, Some("m1")));
        assert_eq!(store.get("KEY"), Ok(None));
        // Another process stores it: seen at the next start.
        backend(&path, Some("m1")).set("KEY", "theirs").unwrap();
        assert_eq!(store.get("KEY"), Ok(None));
        assert_eq!(store.set("KEY", "mine"), Ok(()));
        assert_eq!(store.get("KEY"), Ok(Some("mine".to_owned())));
        assert_eq!(
            Store::new(backend(&path, Some("m1"))).get("KEY"),
            Ok(Some("mine".to_owned()))
        );
    }
}
