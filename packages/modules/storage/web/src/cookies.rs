//! Browser `document.cookie` implementation of [`nativeview_storage::CookieBackend`] via
//! zero-`web-sys` `wasm_bindgen(inline_js)` on `wasm32`, backed by [`nativeview_storage::CookieJar`]
//! on native hosts.

use nativeview_storage::{CookieBackend, CookieOptions, StorageError};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_storage::{CookieJar, CookieOrigin};

#[cfg(target_arch = "wasm32")]
mod wasm {
    use js_sys::Array;
    use nativeview_storage::{
        parse_cookie_header, serialize_set_cookie, validate_cookie_name, validate_cookie_options,
        CookieOptions, StorageError,
    };
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = r#"
function nvCookieClassify(err) {
  const name = (err && typeof err.name === "string") ? err.name : "";
  const msg = (err && typeof err.message === "string") ? err.message : String(err);
  if (name === "SecurityError") return ["unavailable", msg];
  return ["io", msg];
}

export function nvCookieReadAll() {
  try {
    const doc = (globalThis.window && globalThis.window.document) || globalThis.document;
    if (!doc || typeof doc.cookie !== "string") {
      return [false, "unavailable", "document.cookie is not available in this environment"];
    }
    return [true, doc.cookie, ""];
  } catch (err) {
    const [kind, msg] = nvCookieClassify(err);
    return [false, kind === "io" ? "unavailable" : kind, msg];
  }
}

export function nvCookieWrite(assignment) {
  try {
    const doc = (globalThis.window && globalThis.window.document) || globalThis.document;
    if (!doc || typeof doc.cookie !== "string") {
      return [false, "unavailable", "document.cookie is not available in this environment"];
    }
    doc.cookie = assignment;
    return [true, "", ""];
  } catch (err) {
    const [kind, msg] = nvCookieClassify(err);
    return [false, kind, msg];
  }
}
export function nvCookieLocationContext() {
  try {
    const loc = (globalThis.window && globalThis.window.location) || globalThis.location;
    const pathname = (loc && typeof loc.pathname === "string" && loc.pathname.startsWith("/")) ? loc.pathname : "/";
    const hostname = (loc && typeof loc.hostname === "string") ? loc.hostname : "";
    return [pathname, hostname];
  } catch {}
  return ["/", ""];
}
"#)]
    extern "C" {
        #[wasm_bindgen(js_name = nvCookieReadAll)]
        fn nv_cookie_read_all() -> Array;
        #[wasm_bindgen(js_name = nvCookieWrite)]
        fn nv_cookie_write(assignment: &str) -> Array;
        #[wasm_bindgen(js_name = nvCookieLocationContext)]
        fn nv_cookie_location_context() -> Array;
    }

    fn decode_err(arr: &Array) -> StorageError {
        let kind = arr.get(1).as_string().unwrap_or_default();
        let msg = arr
            .get(2)
            .as_string()
            .unwrap_or_else(|| "document.cookie operation failed".to_owned());
        if kind == "unavailable" {
            StorageError::Unavailable(msg)
        } else {
            StorageError::Io(msg)
        }
    }

    pub(super) fn read_all() -> Result<Vec<(String, String)>, StorageError> {
        let arr = nv_cookie_read_all();
        if !arr.get(0).as_bool().unwrap_or(false) {
            return Err(decode_err(&arr));
        }
        let raw = arr.get(1).as_string().unwrap_or_default();
        Ok(parse_cookie_header(&raw))
    }

    pub(super) fn get(name: &str) -> Result<Option<String>, StorageError> {
        validate_cookie_name(name)?;
        let pairs = read_all()?;
        Ok(pairs.into_iter().find(|(k, _)| k == name).map(|(_, v)| v))
    }

    pub(super) fn set(name: &str, value: &str, options: &CookieOptions) -> Result<(), StorageError> {
        let assignment = serialize_set_cookie(name, value, options)?;
        let arr = nv_cookie_write(&assignment);
        if arr.get(0).as_bool().unwrap_or(false) {
            Ok(())
        } else {
            Err(decode_err(&arr))
        }
    }

    pub(super) fn delete(name: &str, options: &CookieOptions) -> Result<(), StorageError> {
        validate_cookie_name(name)?;
        validate_cookie_options(options)?;
        let mut expire = options.clone();
        expire.max_age_secs = Some(0);
        expire.expires_unix_secs = Some(0);
        set(name, "", &expire)
    }

    fn ancestor_paths(pathname: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut push_if_matching = |p: String| {
            if nativeview_storage::cookie_path_matches(pathname, &p) && !out.contains(&p) {
                out.push(p);
            }
        };
        if pathname.starts_with('/') {
            push_if_matching(pathname.to_owned());
        }
        let trimmed = pathname.trim_end_matches('/');
        if !trimmed.is_empty() && trimmed.starts_with('/') {
            let mut cur = trimmed;
            loop {
                push_if_matching(cur.to_owned());
                push_if_matching(format!("{cur}/"));
                match cur.rfind('/') {
                    Some(0) | None => break,
                    Some(idx) => cur = &cur[..idx],
                }
            }
        }
        push_if_matching("/".to_owned());
        out
    }

    fn candidate_domains(hostname: &str) -> Vec<Option<String>> {
        let mut out: Vec<Option<String>> = vec![None];
        let trimmed = hostname.trim().trim_matches('.');
        if trimmed.is_empty() || trimmed.contains(':') || trimmed.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return out;
        }
        let labels: Vec<&str> = trimmed.split('.').filter(|s| !s.is_empty()).collect();
        for start in 0..labels.len() {
            let suffix = labels[start..].join(".");
            if labels.len() - start >= 2 || start == 0 {
                out.push(Some(suffix));
            }
        }
        out
    }

    pub(super) fn clear_all() -> Result<(), StorageError> {
        let pairs = read_all()?;
        if pairs.is_empty() {
            return Ok(());
        }
        let ctx = nv_cookie_location_context();
        let pathname = ctx.get(0).as_string().unwrap_or_else(|| "/".to_owned());
        let hostname = ctx.get(1).as_string().unwrap_or_default();
        let paths = ancestor_paths(&pathname);
        let domains = candidate_domains(&hostname);
        let mut targeted = Vec::new();
        for (name, _) in pairs {
            if validate_cookie_name(&name).is_ok() {
                if !targeted.contains(&name) {
                    targeted.push(name.clone());
                }
                for domain in &domains {
                    let base = match domain {
                        Some(d) => CookieOptions::default().with_domain(d.clone()),
                        None => CookieOptions::default(),
                    };
                    delete(&name, &base)?;
                    for path in &paths {
                        let opts = base.clone().with_path(path.clone());
                        delete(&name, &opts)?;
                    }
                }
            }
        }
        let remaining: Vec<String> = read_all()?
            .into_iter()
            .map(|(n, _)| n)
            .filter(|n| targeted.contains(n))
            .collect();
        if !remaining.is_empty() {
            return Err(StorageError::Io(format!(
                "failed to clear accessible cookies: {}",
                remaining.join(", ")
            )));
        }
        Ok(())
    }
}

/// Browser `document.cookie` store on `wasm32`, backed by [`nativeview_storage::CookieJar`] on
/// native hosts so portable app code and host tests share one API.
pub struct BrowserCookieStore {
    #[cfg(not(target_arch = "wasm32"))]
    inner: CookieJar,
}

impl Default for BrowserCookieStore {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserCookieStore {
    /// Creates a [`BrowserCookieStore`] targeting `document.cookie` on `wasm32` (or a default
    /// `https://app.local/` [`CookieJar`] on native targets).
    #[must_use]
    pub fn new() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self {}
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self {
                inner: CookieJar::new(CookieOrigin::default()),
            }
        }
    }
}

impl CookieBackend for BrowserCookieStore {
    fn get(&self, name: &str) -> Result<Option<String>, StorageError> {
        #[cfg(target_arch = "wasm32")]
        {
            wasm::get(name)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.get(name)
        }
    }

    fn set(&self, name: &str, value: &str, options: &CookieOptions) -> Result<(), StorageError> {
        #[cfg(target_arch = "wasm32")]
        {
            wasm::set(name, value, options)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.set(name, value, options)
        }
    }

    fn delete(&self, name: &str, options: &CookieOptions) -> Result<(), StorageError> {
        #[cfg(target_arch = "wasm32")]
        {
            wasm::delete(name, options)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.delete(name, options)
        }
    }

    fn list(&self) -> Result<Vec<(String, String)>, StorageError> {
        #[cfg(target_arch = "wasm32")]
        {
            wasm::read_all()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.list()
        }
    }

    fn clear_all(&self) -> Result<(), StorageError> {
        #[cfg(target_arch = "wasm32")]
        {
            wasm::clear_all()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.clear_all()
        }
    }
}
