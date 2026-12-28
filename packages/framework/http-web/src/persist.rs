//! Minimal-WASM browser `localStorage` / `sessionStorage` [`QueryPersister`] without `web-sys`.

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use nativeview_query::persist::{PersistError, QueryPersister, MAX_PERSIST_ENVELOPE_BYTES};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export function nvStorageOpen(session) {
  const s = session ? globalThis.sessionStorage : globalThis.localStorage;
  if (!s) throw new Error(session ? "sessionStorage unavailable" : "localStorage unavailable");
  return s;
}
export function nvStorageSet(s, key, value) {
  s.setItem(key, value);
}
export function nvStorageGet(s, key) {
  const v = s.getItem(key);
  return v === null || v === undefined ? undefined : String(v);
}
export function nvStorageRemove(s, key) {
  s.removeItem(key);
}
"#)]
extern "C" {
    #[wasm_bindgen(catch, js_name = nvStorageOpen)]
    fn nv_storage_open(session: bool) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch, js_name = nvStorageSet)]
    fn nv_storage_set(storage: &JsValue, key: &str, value: &str) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, js_name = nvStorageGet)]
    fn nv_storage_get(storage: &JsValue, key: &str) -> Result<Option<String>, JsValue>;

    #[wasm_bindgen(catch, js_name = nvStorageRemove)]
    fn nv_storage_remove(storage: &JsValue, key: &str) -> Result<(), JsValue>;
}

pub(crate) fn open_storage(session: bool) -> Result<JsValue, PersistError> {
    nv_storage_open(session).map_err(|err| {
        let kind = if session {
            "sessionStorage"
        } else {
            "localStorage"
        };
        PersistError::Storage(format!("{kind} unavailable: {err:?}"))
    })
}

pub(crate) fn storage_get_item(storage: &JsValue, key: &str) -> Result<Option<String>, String> {
    nv_storage_get(storage, key).map_err(|err| format!("storage.getItem failed: {err:?}"))
}

pub(crate) fn storage_set_item(storage: &JsValue, key: &str, value: &str) -> Result<(), String> {
    nv_storage_set(storage, key, value).map_err(|err| format!("storage.setItem failed: {err:?}"))
}

pub(crate) fn storage_remove_item(storage: &JsValue, key: &str) -> Result<(), String> {
    nv_storage_remove(storage, key).map_err(|err| format!("storage.removeItem failed: {err:?}"))
}

/// Browser `localStorage` / `sessionStorage` [`QueryPersister`] storing base64-encoded `NVQP`
/// binary envelopes without pulling in `web-sys`.
#[derive(Clone)]
pub struct WebStoragePersister {
    storage: JsValue,
}

impl WebStoragePersister {
    /// Connects to `globalThis.localStorage`.
    pub fn local_storage() -> Result<Self, PersistError> {
        let storage = nv_storage_open(false)
            .map_err(|err| PersistError::Storage(format!("localStorage unavailable: {err:?}")))?;
        Ok(Self { storage })
    }

    /// Connects to `globalThis.sessionStorage`.
    pub fn session_storage() -> Result<Self, PersistError> {
        let storage = nv_storage_open(true)
            .map_err(|err| PersistError::Storage(format!("sessionStorage unavailable: {err:?}")))?;
        Ok(Self { storage })
    }
}

impl QueryPersister for WebStoragePersister {
    fn save(&self, key: &str, bytes: &[u8]) -> Result<(), PersistError> {
        if bytes.len() > MAX_PERSIST_ENVELOPE_BYTES {
            return Err(PersistError::TooLarge(bytes.len()));
        }
        let encoded = BASE64_STANDARD.encode(bytes);
        nv_storage_set(&self.storage, key, &encoded)
            .map_err(|err| PersistError::Storage(format!("storage.setItem failed: {err:?}")))
    }

    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistError> {
        let item = nv_storage_get(&self.storage, key)
            .map_err(|err| PersistError::Storage(format!("storage.getItem failed: {err:?}")))?;
        match item {
            None => Ok(None),
            Some(encoded) => {
                // Base64 expands 3 bytes -> 4 chars; reject obviously oversized strings before decode.
                let max_b64_len = (MAX_PERSIST_ENVELOPE_BYTES / 3 + 2) * 4;
                if encoded.len() > max_b64_len {
                    return Err(PersistError::TooLarge(encoded.len()));
                }
                let bytes = BASE64_STANDARD.decode(encoded.as_bytes()).map_err(|err| {
                    PersistError::Storage(format!("invalid base64 in Web Storage: {err}"))
                })?;
                if bytes.len() > MAX_PERSIST_ENVELOPE_BYTES {
                    return Err(PersistError::TooLarge(bytes.len()));
                }
                Ok(Some(bytes))
            }
        }
    }

    fn remove(&self, key: &str) -> Result<(), PersistError> {
        nv_storage_remove(&self.storage, key)
            .map_err(|err| PersistError::Storage(format!("storage.removeItem failed: {err:?}")))
    }
}
