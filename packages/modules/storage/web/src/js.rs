//! Zero-`web-sys` `wasm_bindgen(inline_js)` bridge to browser `window.localStorage` and
//! `window.sessionStorage`.

use js_sys::Array;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::driver::{DriverError, KeyValueDriver};

const STORAGE_KIND_LOCAL: u8 = 0;
const STORAGE_KIND_SESSION: u8 = 1;

#[wasm_bindgen(inline_js = r#"
function nvClassifyError(err) {
  const name = (err && typeof err.name === "string") ? err.name : "";
  const code = (err && typeof err.code === "number") ? err.code : 0;
  const msg = (err && typeof err.message === "string") ? err.message : String(err);
  if (
    name === "QuotaExceededError" ||
    name === "NS_ERROR_DOM_QUOTA_REACHED" ||
    code === 22 ||
    code === 1014
  ) {
    return ["quota", msg];
  }
  if (name === "SecurityError" || code === 18) {
    return ["unavailable", msg];
  }
  return ["io", msg];
}

function nvResolveStorage(kind) {
  const prop = kind === 1 ? "sessionStorage" : "localStorage";
  try {
    const s = (globalThis.window && globalThis.window[prop]) || globalThis[prop];
    if (!s || typeof s.getItem !== "function" || typeof s.setItem !== "function") {
      return [null, "unavailable", `window.${prop} is not available in this environment`];
    }
    return [s, "", ""];
  } catch (err) {
    const [ek, msg] = nvClassifyError(err);
    return [null, ek === "io" ? "unavailable" : ek, msg];
  }
}

export function nvStorageProbe(kind) {
  const [s, ek, msg] = nvResolveStorage(kind);
  if (!s) return [false, ek, msg];
  try {
    void s.length;
    return [true, "", ""];
  } catch (err) {
    const [k, m] = nvClassifyError(err);
    return [false, k, m];
  }
}

export function nvStorageGet(kind, key) {
  const [s, ek, msg] = nvResolveStorage(kind);
  if (!s) return [false, ek, msg];
  try {
    const val = s.getItem(key);
    return [true, val === null || val === undefined ? null : String(val), ""];
  } catch (err) {
    const [k, m] = nvClassifyError(err);
    return [false, k, m];
  }
}

export function nvStorageSet(kind, key, value) {
  const [s, ek, msg] = nvResolveStorage(kind);
  if (!s) return [false, ek, msg];
  try {
    s.setItem(key, value);
    return [true, "", ""];
  } catch (err) {
    const [k, m] = nvClassifyError(err);
    return [false, k, m];
  }
}

export function nvStorageRemove(kind, key) {
  const [s, ek, msg] = nvResolveStorage(kind);
  if (!s) return [false, ek, msg];
  try {
    s.removeItem(key);
    return [true, "", ""];
  } catch (err) {
    const [k, m] = nvClassifyError(err);
    return [false, k, m];
  }
}

export function nvStorageKeysWithPrefix(kind, prefix) {
  const [s, ek, msg] = nvResolveStorage(kind);
  if (!s) return [false, ek, msg];
  try {
    const out = [];
    const len = s.length >>> 0;
    for (let i = 0; i < len; i++) {
      const k = s.key(i);
      if (typeof k === "string" && k.startsWith(prefix)) {
        out.push(k);
      }
    }
    return [true, out, ""];
  } catch (err) {
    const [k, m] = nvClassifyError(err);
    return [false, k, m];
  }
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvStorageProbe)]
    fn nv_storage_probe(kind: u8) -> Array;

    #[wasm_bindgen(js_name = nvStorageGet)]
    fn nv_storage_get(kind: u8, key: &str) -> Array;

    #[wasm_bindgen(js_name = nvStorageSet)]
    fn nv_storage_set(kind: u8, key: &str, value: &str) -> Array;

    #[wasm_bindgen(js_name = nvStorageRemove)]
    fn nv_storage_remove(kind: u8, key: &str) -> Array;

    #[wasm_bindgen(js_name = nvStorageKeysWithPrefix)]
    fn nv_storage_keys_with_prefix(kind: u8, prefix: &str) -> Array;
}

fn decode_driver_error(arr: &Array) -> DriverError {
    let kind = arr.get(1).as_string().unwrap_or_default();
    let msg = arr
        .get(2)
        .as_string()
        .unwrap_or_else(|| "browser Web Storage operation failed".to_owned());
    match kind.as_str() {
        "quota" => DriverError::QuotaExceeded(msg),
        "unavailable" => DriverError::Unavailable(msg),
        _ => DriverError::Other(msg),
    }
}

fn probe_kind(kind: u8) -> Result<(), DriverError> {
    let arr = nv_storage_probe(kind);
    if arr.get(0).as_bool().unwrap_or(false) {
        Ok(())
    } else {
        Err(decode_driver_error(&arr))
    }
}

fn get_kind(kind: u8, key: &str) -> Result<Option<String>, DriverError> {
    let arr = nv_storage_get(kind, key);
    if arr.get(0).as_bool().unwrap_or(false) {
        let val = arr.get(1);
        if val.is_null() || val.is_undefined() {
            Ok(None)
        } else {
            Ok(val.as_string())
        }
    } else {
        Err(decode_driver_error(&arr))
    }
}

fn set_kind(kind: u8, key: &str, value: &str) -> Result<(), DriverError> {
    let arr = nv_storage_set(kind, key, value);
    if arr.get(0).as_bool().unwrap_or(false) {
        Ok(())
    } else {
        Err(decode_driver_error(&arr))
    }
}

fn remove_kind(kind: u8, key: &str) -> Result<(), DriverError> {
    let arr = nv_storage_remove(kind, key);
    if arr.get(0).as_bool().unwrap_or(false) {
        Ok(())
    } else {
        Err(decode_driver_error(&arr))
    }
}

fn keys_kind(kind: u8, prefix: &str) -> Result<Vec<String>, DriverError> {
    let arr = nv_storage_keys_with_prefix(kind, prefix);
    if !arr.get(0).as_bool().unwrap_or(false) {
        return Err(decode_driver_error(&arr));
    }
    let raw_list: Array = arr.get(1).unchecked_into();
    let len = raw_list.length();
    let mut out = Vec::with_capacity(len as usize);
    for i in 0..len {
        if let Some(s) = raw_list.get(i).as_string() {
            out.push(s);
        }
    }
    Ok(out)
}

/// Zero-sized [`KeyValueDriver`] delegating synchronously to `window.localStorage`.
#[derive(Debug, Default, Clone, Copy)]
pub struct BrowserLocalStorageDriver;

impl KeyValueDriver for BrowserLocalStorageDriver {
    fn is_available(&self) -> Result<(), DriverError> {
        probe_kind(STORAGE_KIND_LOCAL)
    }

    fn get_item(&self, key: &str) -> Result<Option<String>, DriverError> {
        get_kind(STORAGE_KIND_LOCAL, key)
    }

    fn set_item(&self, key: &str, value: &str) -> Result<(), DriverError> {
        set_kind(STORAGE_KIND_LOCAL, key, value)
    }

    fn remove_item(&self, key: &str) -> Result<(), DriverError> {
        remove_kind(STORAGE_KIND_LOCAL, key)
    }

    fn keys_with_prefix(&self, prefix: &str) -> Result<Vec<String>, DriverError> {
        keys_kind(STORAGE_KIND_LOCAL, prefix)
    }
}

/// Zero-sized [`KeyValueDriver`] delegating synchronously to `window.sessionStorage`.
#[derive(Debug, Default, Clone, Copy)]
pub struct BrowserSessionStorageDriver;

impl KeyValueDriver for BrowserSessionStorageDriver {
    fn is_available(&self) -> Result<(), DriverError> {
        probe_kind(STORAGE_KIND_SESSION)
    }

    fn get_item(&self, key: &str) -> Result<Option<String>, DriverError> {
        get_kind(STORAGE_KIND_SESSION, key)
    }

    fn set_item(&self, key: &str, value: &str) -> Result<(), DriverError> {
        set_kind(STORAGE_KIND_SESSION, key, value)
    }

    fn remove_item(&self, key: &str) -> Result<(), DriverError> {
        remove_kind(STORAGE_KIND_SESSION, key)
    }

    fn keys_with_prefix(&self, prefix: &str) -> Result<Vec<String>, DriverError> {
        keys_kind(STORAGE_KIND_SESSION, prefix)
    }
}
