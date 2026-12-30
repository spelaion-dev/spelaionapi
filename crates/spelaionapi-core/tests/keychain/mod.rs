//! A keychain in memory: a test neither reads nor changes the one of the system.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use spelaion_files::Secret;
use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::secret_reading::SecretSources;

#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, String>>);

impl Keychain for Memory {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(self.0.lock().unwrap().get(entry).map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        let secret = secret.expose().to_owned();
        self.0.lock().unwrap().insert(entry.to_owned(), secret);
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.0.lock().unwrap().remove(entry);
        Ok(())
    }
}

/// The system's, with an empty keychain of its own.
pub fn sources() -> SecretSources {
    SecretSources {
        keychain: Arc::new(Memory::default()),
        ..SecretSources::system()
    }
}
