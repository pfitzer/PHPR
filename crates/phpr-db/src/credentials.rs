//! Where passwords are kept: the system keychain (Windows Credential Manager, macOS Keychain, the
//! Secret Service). A password never goes into the settings file.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::{DbError, Password};

/// The name PHPR's entries have in the keychain.
const SERVICE: &str = "PHPR data source";

/// A place for the passwords of data sources, by the id of the data source.
pub trait PasswordStore: Send + Sync {
    /// Keeps the password, replacing an older one.
    ///
    /// # Errors
    /// [`DbError::Keychain`] if the store cannot be used.
    fn save(&self, id: &str, password: &Password) -> Result<(), DbError>;

    /// The saved password, or `None` if there is none.
    ///
    /// # Errors
    /// [`DbError::Keychain`] if the store cannot be used.
    fn load(&self, id: &str) -> Result<Option<Password>, DbError>;

    /// Forgets the password (no error if there is none).
    ///
    /// # Errors
    /// [`DbError::Keychain`] if the store cannot be used.
    fn delete(&self, id: &str) -> Result<(), DbError>;
}

/// The system keychain.
#[derive(Debug, Default, Clone, Copy)]
pub struct Keychain;

fn failed(err: &keyring::Error) -> DbError {
    DbError::Keychain {
        message: err.to_string(),
    }
}

impl PasswordStore for Keychain {
    fn save(&self, id: &str, password: &Password) -> Result<(), DbError> {
        keyring::Entry::new(SERVICE, id)
            .and_then(|entry| entry.set_password(password.expose()))
            .map_err(|err| failed(&err))
    }

    fn load(&self, id: &str) -> Result<Option<Password>, DbError> {
        match keyring::Entry::new(SERVICE, id).and_then(|entry| entry.get_password()) {
            Ok(text) => Ok(Some(Password::new(text))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(failed(&err)),
        }
    }

    fn delete(&self, id: &str) -> Result<(), DbError> {
        match keyring::Entry::new(SERVICE, id).and_then(|entry| entry.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(failed(&err)),
        }
    }
}

/// Passwords kept in memory only, for tests and for systems without a keychain.
#[derive(Debug, Default)]
pub struct MemoryStore(Mutex<HashMap<String, Password>>);

impl PasswordStore for MemoryStore {
    fn save(&self, id: &str, password: &Password) -> Result<(), DbError> {
        if let Ok(mut passwords) = self.0.lock() {
            passwords.insert(id.to_owned(), password.clone());
        }
        Ok(())
    }

    fn load(&self, id: &str) -> Result<Option<Password>, DbError> {
        Ok(self
            .0
            .lock()
            .ok()
            .and_then(|passwords| passwords.get(id).cloned()))
    }

    fn delete(&self, id: &str) -> Result<(), DbError> {
        if let Ok(mut passwords) = self.0.lock() {
            passwords.remove(id);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memory_store_saves_replaces_and_forgets() {
        let store = MemoryStore::default();
        assert_eq!(store.load("a").unwrap(), None);
        store.save("a", &Password::new("one")).unwrap();
        store.save("a", &Password::new("two")).unwrap();
        assert_eq!(store.load("a").unwrap(), Some(Password::new("two")));
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert_eq!(store.load("a").unwrap(), None);
    }

    /// The real keychain, only where the maintainer asks for it (`PHPR_TEST_KEYCHAIN=1`): CI
    /// runners have no unlocked keychain.
    #[test]
    fn the_system_keychain_round_trips_a_password() {
        if std::env::var_os("PHPR_TEST_KEYCHAIN").is_none() {
            return;
        }
        let id = format!("test-{}", std::process::id());
        let store = Keychain;
        store.save(&id, &Password::new("pw")).unwrap();
        assert_eq!(store.load(&id).unwrap(), Some(Password::new("pw")));
        store.delete(&id).unwrap();
        assert_eq!(store.load(&id).unwrap(), None);
    }
}
