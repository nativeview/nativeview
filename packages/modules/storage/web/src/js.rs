//! Zero-`web-sys` `wasm_bindgen(inline_js)` bridge to browser `window.localStorage`.

use js_sys::Array;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::driver::{DriverError, KeyValueDriver};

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

function nvResolveStorage() {
  try {
    const s = (globalThis.window && globalThis.window.localStorage) || globalThis.localStorage;
    if (!s || typeof s.getItem !== "function" || typeof s.setItem !== "function") {
      return [null, "unavailable", "window.localStorage is not available in this environment"];
    }
    return [s, "", ""];
  } catch (err) {
    const [kind, msg] = nvClassifyError(err);
    return [null, kind === "io" ? "unavailable" : kind, msg];
  }
}

export function nvStorageProbe() {
  const [s, kind, msg] = nvResolveStorage();
  if (!s) return [false, kind, msg];
  try {
    void s.length;
    return [true, "", ""];
  } catch (err) {
    const [ek, em] = nvClassifyError(err);
    return [false, ek, em];
  }
}

export function nvStorageGet(key) {
  const [s, kind, msg] = nvResolveStorage();
  if (!s) return [false, kind, msg];
  try {
    const val = s.getItem(key);
    return [true, val === null || val === undefined ? null : String(val), ""];
  } catch (err) {
    const [ek, em] = nvClassifyError(err);
    return [false, ek, em];
  }
}

export function nvStorageSet(key, value) {
  const [s, kind, msg] = nvResolveStorage();
  if (!s) return [false, kind, msg];
  try {
    s.setItem(key, value);
    return [true, "", ""];
  } catch (err) {
    const [ek, em] = nvClassifyError(err);
    return [false, ek, em];
  }
}

export function nvStorageRemove(key) {
  const [s, kind, msg] = nvResolveStorage();
  if (!s) return [false, kind, msg];
  try {
    s.removeItem(key);
    return [true, "", ""];
  } catch (err) {
    const [ek, em] = nvClassifyError(err);
    return [false, ek, em];
  }
}

export function nvStorageKeysWithPrefix(prefix) {
  const [s, kind, msg] = nvResolveStorage();
  if (!s) return [false, kind, msg];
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
    const [ek, em] = nvClassifyError(err);
    return [false, ek, em];
  }
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvStorageProbe)]
    fn nv_storage_probe() -> Array;

    #[wasm_bindgen(js_name = nvStorageGet)]
    fn nv_storage_get(key: &str) -> Array;

    #[wasm_bindgen(js_name = nvStorageSet)]
    fn nv_storage_set(key: &str, value: &str) -> Array;

    #[wasm_bindgen(js_name = nvStorageRemove)]
    fn nv_storage_remove(key: &str) -> Array;

    #[wasm_bindgen(js_name = nvStorageKeysWithPrefix)]
    fn nv_storage_keys_with_prefix(prefix: &str) -> Array;
}

fn decode_driver_error(arr: &Array) -> DriverError {
    let kind = arr.get(1).as_string().unwrap_or_default();
    let msg = arr
        .get(2)
        .as_string()
        .unwrap_or_else(|| "browser localStorage operation failed".to_owned());
    match kind.as_str() {
        "quota" => DriverError::QuotaExceeded(msg),
        "unavailable" => DriverError::Unavailable(msg),
        _ => DriverError::Other(msg),
    }
}

/// Zero-sized [`KeyValueDriver`] delegating synchronously to `window.localStorage`.
#[derive(Debug, Default, Clone, Copy)]
pub struct BrowserLocalStorageDriver;

impl KeyValueDriver for BrowserLocalStorageDriver {
    fn is_available(&self) -> Result<(), DriverError> {
        let arr = nv_storage_probe();
        if arr.get(0).as_bool().unwrap_or(false) {
            Ok(())
        } else {
            Err(decode_driver_error(&arr))
        }
    }

    fn get_item(&self, key: &str) -> Result<Option<String>, DriverError> {
        let arr = nv_storage_get(key);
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

    fn set_item(&self, key: &str, value: &str) -> Result<(), DriverError> {
        let arr = nv_storage_set(key, value);
        if arr.get(0).as_bool().unwrap_or(false) {
            Ok(())
        } else {
            Err(decode_driver_error(&arr))
        }
    }

    fn remove_item(&self, key: &str) -> Result<(), DriverError> {
        let arr = nv_storage_remove(key);
        if arr.get(0).as_bool().unwrap_or(false) {
            Ok(())
        } else {
            Err(decode_driver_error(&arr))
        }
    }

    fn keys_with_prefix(&self, prefix: &str) -> Result<Vec<String>, DriverError> {
        let arr = nv_storage_keys_with_prefix(prefix);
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
}
