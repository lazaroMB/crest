//! crest's secrets in the system keyring (service [`KEYRING_SERVICE`], one
//! entry per secret name), read at most once per process.
//!
//! Every read of the keyring can ask the user: macOS shows a password
//! dialog for each entry crest is not yet trusted for, and again on every
//! read when the user answers "Allow" instead of "Always Allow". So the
//! first answer for a name is kept in memory, whatever it was (a value, no
//! entry, or an error such as a refused dialog), and later reads of that
//! name do not reach the keyring. [`set`] and [`delete`] go to the keyring
//! and update what is kept; when the keyring refuses the write, what is
//! kept stays as it was (a refused write changed nothing), so the name is
//! not read, and asked for, again.
//!
//! With [`KEYRING_ENV`] set to `off` the keyring is never touched: reads
//! find nothing and writes fail. It is for builds the keyring cannot trust
//! (an unsigned development build on macOS asks for the password again
//! after every rebuild); the keys then come from the environment.
//!
//! The calls may block (D-Bus, Keychain): make them off the async runtime.

use std::collections::HashMap;
use std::fmt;
use std::sync::{LazyLock, Mutex, PoisonError};

use crate::KEYRING_SERVICE;

/// Environment variable that turns the keyring off when it is `off`.
pub const KEYRING_ENV: &str = "CREST_KEYRING";

/// The keyring could not be used (unavailable, locked, access refused).
/// The text never holds a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretError(pub String);

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SecretError {}

/// The secret `name`, `None` when the keyring has no such entry.
///
/// # Errors
///
/// When the keyring cannot be used. The failure is remembered too: the
/// next read of `name` fails the same way without asking the keyring.
pub fn get(name: &str) -> Result<Option<String>, SecretError> {
    STORE.get(name)
}

/// Stores `value` as the secret `name`, replacing the previous one.
///
/// # Errors
///
/// When the keyring cannot be used.
pub fn set(name: &str, value: &str) -> Result<(), SecretError> {
    STORE.set(name, value)
}

/// Deletes the secret `name`; `false` when there was none.
///
/// # Errors
///
/// When the keyring cannot be used.
pub fn delete(name: &str) -> Result<bool, SecretError> {
    STORE.delete(name)
}

static STORE: LazyLock<Store<Keyring>> = LazyLock::new(|| Store::new(Keyring));

/// Where the secrets live.
trait Backend {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError>;
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError>;
    fn delete(&self, name: &str) -> Result<bool, SecretError>;
}

/// The system keyring.
struct Keyring;

impl Keyring {
    fn entry(name: &str) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(KEYRING_SERVICE, name).map_err(error)
    }
}

fn error(err: keyring::Error) -> SecretError {
    SecretError(err.to_string())
}

/// Whether `value`, the content of [`KEYRING_ENV`], turns the keyring off.
fn is_off(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim().eq_ignore_ascii_case("off"))
}

fn keyring_off() -> bool {
    is_off(std::env::var(KEYRING_ENV).ok().as_deref())
}

fn off_error() -> SecretError {
    SecretError(format!("the keyring is off ({KEYRING_ENV}=off)"))
}

impl Backend for Keyring {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        if keyring_off() {
            return Ok(None);
        }
        match Self::entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(error(err)),
        }
    }

    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        if keyring_off() {
            return Err(off_error());
        }
        Self::entry(name)?.set_password(value).map_err(error)
    }

    fn delete(&self, name: &str) -> Result<bool, SecretError> {
        if keyring_off() {
            return Err(off_error());
        }
        match Self::entry(name)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(err) => Err(error(err)),
        }
    }
}

/// A backend and the first answer it gave for each name.
struct Store<B> {
    backend: B,
    /// Held across the backend call, so two first reads of one name ask
    /// the keyring (and the user) once.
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
            tracing::debug!(name, error = %err, "the keyring refused a read");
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

    /// An in-memory keyring that counts its reads and can refuse them.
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
    fn only_off_turns_the_keyring_off() {
        assert!(is_off(Some("off")));
        assert!(is_off(Some(" OFF ")));
        assert!(!is_off(None));
        assert!(!is_off(Some("")));
        assert!(!is_off(Some("on")));
        assert!(!is_off(Some("0")));
    }

    #[test]
    fn a_name_is_read_from_the_keyring_once() {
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
        // Still the first answer: the user is not asked a second time.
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
        // Neither the writes nor the reads after them read the keyring.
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

        // Still the old value, without asking the keyring again.
        assert_eq!(store.get("KEY"), Ok(Some("old".to_owned())));
        assert_eq!(store.backend.reads.get(), 1);
    }
}
