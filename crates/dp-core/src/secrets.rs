//! Secrets (the GitHub token) live only in the OS credential store: Windows Credential Manager,
//! macOS Keychain, Secret Service on Linux. Never in `dot-project.json`, logs or the UI state.
//! A test data folder (`DP_DATA_DIR`) uses its own service name so tests never touch real ones.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>>;
    fn set(&self, key: &str, value: &str) -> Result<()>;
    fn delete(&self, key: &str) -> Result<()>;
}

pub struct OsSecrets {
    service: String,
}

impl OsSecrets {
    /// "Dot Publisher" for the real data folder, "Dot Publisher (test xxxxxxxx)" for `DP_DATA_DIR`
    pub fn new(test_folder: Option<&Path>) -> Self {
        let service = match test_folder {
            Some(dir) => {
                let hash = Sha256::digest(dir.to_string_lossy().as_bytes());
                format!("Dot Publisher (test {})", hex::encode(&hash[..4]))
            }
            None => "Dot Publisher".to_owned(),
        };
        Self { service }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(&self.service, key).map_err(|e| Error::Invalid(format!("credential store: {e}")))
    }
}

impl SecretStore for OsSecrets {
    fn get(&self, key: &str) -> Result<Option<String>> {
        match self.entry(key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(Error::Invalid(format!("credential store: {e}"))),
        }
    }
    fn set(&self, key: &str, value: &str) -> Result<()> {
        self.entry(key)?
            .set_password(value)
            .map_err(|e| Error::Invalid(format!("credential store: {e}")))
    }
    fn delete(&self, key: &str) -> Result<()> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(Error::Invalid(format!("credential store: {e}"))),
        }
    }
}

/// For tests
#[derive(Default)]
pub struct MemorySecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.0.lock().expect("lock").get(key).cloned())
    }
    fn set(&self, key: &str, value: &str) -> Result<()> {
        self.0.lock().expect("lock").insert(key.to_owned(), value.to_owned());
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<()> {
        self.0.lock().expect("lock").remove(key);
        Ok(())
    }
}
