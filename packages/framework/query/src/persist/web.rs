//! Browser `localStorage` / `sessionStorage` [`QueryPersister`] for `wasm32-unknown-unknown`.

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;

use super::{PersistError, QueryPersister};

/// Browser [`web_sys::Storage`]-backed [`QueryPersister`] storing base64-encoded `NVQP` binary
/// envelopes in `window.localStorage` or `window.sessionStorage`.
#[derive(Debug, Clone)]
pub struct WebStoragePersister {
    storage: web_sys::Storage,
}

impl WebStoragePersister {
    /// Connects to `window.localStorage`.
    pub fn local_storage() -> Result<Self, PersistError> {
        let window = web_sys::window()
            .ok_or_else(|| PersistError::Storage("missing browser window".to_owned()))?;
        let storage = window
            .local_storage()
            .map_err(|err| PersistError::Storage(format!("localStorage access failed: {err:?}")))?
            .ok_or_else(|| PersistError::Storage("localStorage unavailable".to_owned()))?;
        Ok(Self { storage })
    }

    /// Connects to `window.sessionStorage`.
    pub fn session_storage() -> Result<Self, PersistError> {
        let window = web_sys::window()
            .ok_or_else(|| PersistError::Storage("missing browser window".to_owned()))?;
        let storage = window
            .session_storage()
            .map_err(|err| {
                PersistError::Storage(format!("sessionStorage access failed: {err:?}"))
            })?
            .ok_or_else(|| PersistError::Storage("sessionStorage unavailable".to_owned()))?;
        Ok(Self { storage })
    }

    /// Wraps an explicit [`web_sys::Storage`] handle.
    #[inline]
    pub fn from_storage(storage: web_sys::Storage) -> Self {
        Self { storage }
    }
}

impl QueryPersister for WebStoragePersister {
    fn save(&self, key: &str, bytes: &[u8]) -> Result<(), PersistError> {
        let encoded = BASE64_STANDARD.encode(bytes);
        self.storage
            .set_item(key, &encoded)
            .map_err(|err| PersistError::Storage(format!("storage.setItem failed: {err:?}")))
    }

    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistError> {
        let item = self
            .storage
            .get_item(key)
            .map_err(|err| PersistError::Storage(format!("storage.getItem failed: {err:?}")))?;
        match item {
            None => Ok(None),
            Some(encoded) => {
                let bytes = BASE64_STANDARD.decode(encoded.as_bytes()).map_err(|err| {
                    PersistError::Storage(format!("invalid base64 in Web Storage: {err}"))
                })?;
                Ok(Some(bytes))
            }
        }
    }

    fn remove(&self, key: &str) -> Result<(), PersistError> {
        self.storage
            .remove_item(key)
            .map_err(|err| PersistError::Storage(format!("storage.removeItem failed: {err:?}")))
    }
}
