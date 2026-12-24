//! RFC 6265 HTTP Cookie Jar supporting `Domain`, `Path`, `Secure`, `HttpOnly`, `SameSite`,
//! `Max-Age`, `Expires`, optional disk persistence, and cross-origin redirect isolation.

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use minicbor::{Decode, Encode};

use crate::cache::date::parse_http_date_ms;
use crate::cache::store::now_unix_ms;
use crate::spec::{HttpCookie, HttpCookieConfig, HttpCookieMode, HttpCookieSameSite, HttpHeader};
use crate::url::{ParsedUrl, lowercase_key};

#[derive(Debug, Clone, Encode, Decode)]
struct StoredCookie {
    #[n(0)]
    name: String,
    #[n(1)]
    value: String,
    #[n(2)]
    domain: String,
    #[n(3)]
    host_only: bool,
    #[n(4)]
    path: String,
    #[n(5)]
    expires_unix_ms: Option<i64>,
    #[n(6)]
    secure: bool,
    #[n(7)]
    http_only: bool,
    #[n(8)]
    same_site: u8,
    #[n(9)]
    creation_seq: u64,
}

impl StoredCookie {
    /// Whether the cookie is what its name promises (RFC 6265bis §4.1.3).
    fn keeps_its_prefix(&self) -> bool {
        let has = |prefix: &str| {
            let start = self.name.get(..prefix.len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        };
        if has("__Host-") {
            return self.secure && self.host_only && self.path == "/";
        }
        self.secure || !has("__Secure-")
    }

    fn is_expired(&self, now_ms: i64) -> bool {
        self.expires_unix_ms.is_some_and(|exp| exp <= now_ms)
    }

    fn matches(&self, parsed: &ParsedUrl, now_ms: i64) -> bool {
        if self.is_expired(now_ms) {
            return false;
        }
        if self.secure && !parsed.is_https {
            return false;
        }
        let req_host = lowercase_key(&parsed.host);
        if !domain_matches(&req_host, &self.domain, self.host_only) {
            return false;
        }
        let req_path = parsed.path_and_query.split('?').next().unwrap_or("/");
        path_matches(req_path, &self.path)
    }

    fn to_spec(&self) -> HttpCookie {
        let same_site = match self.same_site {
            1 => HttpCookieSameSite::Strict,
            2 => HttpCookieSameSite::CrossSite,
            _ => HttpCookieSameSite::Lax,
        };
        HttpCookie {
            name: self.name.clone(),
            value: self.value.clone(),
            domain: Some(self.domain.clone()),
            path: Some(self.path.clone()),
            expires_unix_ms: self.expires_unix_ms,
            max_age_secs: None,
            secure: self.secure,
            http_only: self.http_only,
            same_site,
        }
    }
}

struct JarInner {
    cookies: Vec<StoredCookie>,
    next_seq: u64,
}

/// What RFC 6265 §6.1 asks for at least, and browsers keep per domain. Servers fill the jar, so it
/// needs a limit.
const MAX_COOKIES: usize = 3000;
const MAX_COOKIES_PER_DOMAIN: usize = 180;
const MAX_COOKIE_BYTES: usize = 4096;

impl JarInner {
    /// Drops the oldest of the cookies in `scope` beyond `limit`. `Secure` ones go last, so that
    /// `http://` cannot push them out.
    fn evict_beyond(&mut self, limit: usize, scope: impl Fn(&StoredCookie) -> bool) {
        while self.cookies.iter().filter(|c| scope(c)).count() > limit {
            let oldest = (0..self.cookies.len())
                .filter(|&i| scope(&self.cookies[i]))
                .min_by_key(|&i| (self.cookies[i].secure, self.cookies[i].creation_seq));
            if let Some(index) = oldest {
                self.cookies.remove(index);
            }
        }
    }
}

/// Thread-safe RFC 6265 cookie jar for an HTTP session.
pub struct CookieJar {
    mode: HttpCookieMode,
    storage_path: Option<PathBuf>,
    persist_lock: Mutex<()>,
    tmp_nonce: AtomicU64,
    inner: Mutex<JarInner>,
}

impl core::fmt::Debug for CookieJar {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("CookieJar")
            .field("mode", &self.mode)
            .field("count", &st.cookies.len())
            .finish()
    }
}

impl CookieJar {
    /// Creates a [`CookieJar`] from `config`, loading persisted cookies when `Persistent`.
    #[must_use]
    pub fn new(config: &HttpCookieConfig) -> Self {
        let storage_path = if config.mode == HttpCookieMode::Persistent {
            config.storage_path.as_ref().map(PathBuf::from)
        } else {
            None
        };
        let mut loaded = Vec::new();
        if let Some(ref path) = storage_path
            && let Ok(bytes) = std::fs::read(path)
            && let Ok(mut list) = minicbor::decode::<Vec<StoredCookie>>(&bytes)
        {
            let now = now_unix_ms();
            list.retain(|c| !c.is_expired(now));
            loaded = list;
        }
        let next_seq = loaded.iter().map(|c| c.creation_seq).max().unwrap_or(0) + 1;
        Self {
            mode: config.mode,
            storage_path,
            persist_lock: Mutex::new(()),
            tmp_nonce: AtomicU64::new(1),
            inner: Mutex::new(JarInner {
                cookies: loaded,
                next_seq,
            }),
        }
    }

    /// Returns `true` when cookie storage/transmission is enabled.
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        !matches!(self.mode, HttpCookieMode::Disabled)
    }

    /// Ingests all `Set-Cookie` headers from a response for `parsed`.
    pub fn store_response_headers(&self, parsed: &ParsedUrl, headers: &[HttpHeader]) {
        if !self.is_enabled() {
            return;
        }
        let now_ms = now_unix_ms();
        let mut changed = false;
        for h in headers {
            if !h.name.eq_ignore_ascii_case("set-cookie") {
                continue;
            }
            if let Some(cookie) = parse_set_cookie(&h.value, parsed, now_ms)
                && self.upsert_stored(cookie, parsed.is_https, now_ms)
            {
                changed = true;
            }
        }
        if changed {
            self.persist();
        }
    }

    /// Inserts or updates one explicit [`HttpCookie`] scoped to `parsed`.
    pub fn set_cookie(&self, parsed: &ParsedUrl, cookie: &HttpCookie) -> bool {
        if !self.is_enabled()
            || !is_valid_cookie_name(&cookie.name)
            || !is_valid_cookie_value(&cookie.value)
        {
            return false;
        }
        if cookie.secure && !parsed.is_https {
            return false;
        }
        let now_ms = now_unix_ms();
        let req_host = lowercase_key(&parsed.host);
        let (domain, host_only) = match cookie.domain.as_deref() {
            Some(d) if !d.trim().is_empty() => match cookie_scope(&req_host, d) {
                Some(scope) => scope,
                None => return false,
            },
            _ => (req_host, true),
        };
        let path = match cookie.path.as_deref() {
            Some(p)
                if p.starts_with('/') && !p.bytes().any(|b| b < 0x20 || b == 0x7F || b == b';') =>
            {
                p.to_owned()
            }
            Some(_) => return false,
            None => default_cookie_path(&parsed.path_and_query),
        };
        let expires_unix_ms = if let Some(max_age) = cookie.max_age_secs {
            if max_age <= 0 {
                Some(0)
            } else {
                Some(now_ms.saturating_add(max_age.saturating_mul(1000)))
            }
        } else {
            cookie.expires_unix_ms
        };
        let same_site = cookie.same_site as u8;
        let stored = StoredCookie {
            name: cookie.name.clone(),
            value: cookie.value.clone(),
            domain,
            host_only,
            path,
            expires_unix_ms,
            secure: cookie.secure,
            http_only: cookie.http_only,
            same_site,
            creation_seq: 0,
        };
        if !self.upsert_stored(stored, parsed.is_https, now_ms) {
            return false;
        }
        self.persist();
        true
    }

    /// Returns all non-expired cookies matching `parsed`.
    #[must_use]
    pub fn get_cookies(&self, parsed: &ParsedUrl) -> Vec<HttpCookie> {
        if !self.is_enabled() {
            return Vec::new();
        }
        let now_ms = now_unix_ms();
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.cookies.retain(|c| !c.is_expired(now_ms));
        let mut matched: Vec<&StoredCookie> = st
            .cookies
            .iter()
            .filter(|c| c.matches(parsed, now_ms))
            .collect();
        matched.sort_by(|a, b| {
            b.path
                .len()
                .cmp(&a.path.len())
                .then_with(|| a.creation_seq.cmp(&b.creation_seq))
        });
        matched.into_iter().map(StoredCookie::to_spec).collect()
    }

    /// Formats the `Cookie` request header value for `parsed` per RFC 6265 §5.4.
    #[must_use]
    pub fn cookie_header_for(&self, parsed: &ParsedUrl) -> Option<String> {
        let matched = self.get_cookies(parsed);
        if matched.is_empty() {
            return None;
        }
        let mut out = String::new();
        for c in matched {
            if !out.is_empty() {
                out.push_str("; ");
            }
            out.push_str(&c.name);
            out.push('=');
            out.push_str(&c.value);
        }
        Some(out)
    }

    /// Removes all cookies from memory and any persistent storage file.
    pub fn clear(&self) {
        let _persist_guard = self.persist_lock.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.cookies.clear();
        }
        if let Some(ref path) = self.storage_path {
            let _ = std::fs::remove_file(path);
        }
    }

    fn upsert_stored(&self, mut cookie: StoredCookie, parsed_is_https: bool, now_ms: i64) -> bool {
        if cookie.secure && !parsed_is_https {
            return false;
        }
        if cookie.name.len() + cookie.value.len() > MAX_COOKIE_BYTES || !cookie.keeps_its_prefix() {
            return false;
        }
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.cookies.retain(|c| !c.is_expired(now_ms));

        // RFC 6265bis §5.7: an insecure origin may neither replace nor shadow a `Secure` cookie.
        if !parsed_is_https
            && st.cookies.iter().any(|c| {
                c.secure
                    && c.name == cookie.name
                    && (domain_matches(&c.domain, &cookie.domain, false)
                        || domain_matches(&cookie.domain, &c.domain, false))
                    && path_matches(&cookie.path, &c.path)
            })
        {
            return false;
        }

        let existing_idx = st.cookies.iter().position(|c| {
            c.name == cookie.name
                && c.domain == cookie.domain
                && c.host_only == cookie.host_only
                && c.path == cookie.path
        });
        if let Some(idx) = existing_idx {
            let existing = &st.cookies[idx];
            let preserved_seq = existing.creation_seq;
            st.cookies.remove(idx);
            if !cookie.is_expired(now_ms) {
                cookie.creation_seq = preserved_seq;
                st.cookies.push(cookie);
            }
            return true;
        }

        if !cookie.is_expired(now_ms) {
            cookie.creation_seq = st.next_seq;
            st.next_seq = st.next_seq.wrapping_add(1);
            let domain = cookie.domain.clone();
            st.cookies.push(cookie);
            st.evict_beyond(MAX_COOKIES_PER_DOMAIN, |c| c.domain == domain);
            st.evict_beyond(MAX_COOKIES, |_| true);
        }
        true
    }

    fn persist(&self) {
        let Some(ref path) = self.storage_path else {
            return;
        };
        let _persist_guard = self.persist_lock.lock().unwrap_or_else(|e| e.into_inner());
        let now_ms = now_unix_ms();
        let persistent: Vec<StoredCookie> = {
            let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.cookies
                .iter()
                .filter(|c| c.expires_unix_ms.is_some() && !c.is_expired(now_ms))
                .cloned()
                .collect()
        };
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(encoded) = minicbor::to_vec(&persistent) {
            let nonce = self.tmp_nonce.fetch_add(1, Ordering::Relaxed);
            let tmp = path.with_extension(format!("{nonce}.nvcookies.tmp"));
            if std::fs::write(&tmp, &encoded).is_ok() {
                if std::fs::rename(&tmp, path).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}

/// Accepts what user agents accept (RFC 6265bis §5.6), which is wider than the server grammar:
/// names such as `cart[id]` and values such as base64 with `=` padding occur in practice. Only
/// bytes that would break the `Cookie` header are refused.
fn is_valid_cookie_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('=') && is_valid_cookie_value(name)
}

fn is_valid_cookie_value(value: &str) -> bool {
    value.trim().len() == value.len() && value.bytes().all(|b| b >= 0x20 && b != 0x7F && b != b';')
}

fn parse_set_cookie(raw: &str, parsed: &ParsedUrl, now_ms: i64) -> Option<StoredCookie> {
    let mut parts = raw.split(';');
    let first = parts.next()?.trim();
    let (name, value) = first.split_once('=')?;
    let name = name.trim();
    let value = value.trim();
    if !is_valid_cookie_name(name) || !is_valid_cookie_value(value) {
        return None;
    }

    let req_host = lowercase_key(&parsed.host);
    let mut domain = req_host.clone();
    let mut host_only = true;
    let mut path = default_cookie_path(&parsed.path_and_query);
    let mut expires_unix_ms: Option<i64> = None;
    let mut max_age_seen = false;
    let mut secure = false;
    let mut http_only = false;
    let mut same_site = 0u8; // Lax

    for attr in parts {
        let attr = attr.trim();
        if attr.is_empty() {
            continue;
        }
        let (k, v) = attr.split_once('=').unwrap_or((attr, ""));
        let k = k.trim();
        let v = v.trim();
        if k.eq_ignore_ascii_case("domain") {
            if !v.trim_start_matches('.').is_empty() {
                (domain, host_only) = cookie_scope(&req_host, v)?;
            }
        } else if k.eq_ignore_ascii_case("path") {
            if v.starts_with('/') {
                path = v.to_owned();
            }
        } else if k.eq_ignore_ascii_case("max-age") {
            if let Ok(secs) = v.parse::<i64>() {
                max_age_seen = true;
                expires_unix_ms = if secs <= 0 {
                    Some(0)
                } else {
                    Some(now_ms.saturating_add(secs.saturating_mul(1000)))
                };
            }
        } else if k.eq_ignore_ascii_case("expires") && !max_age_seen {
            if let Some(ts) = parse_http_date_ms(v) {
                expires_unix_ms = Some(ts);
            }
        } else if k.eq_ignore_ascii_case("secure") {
            secure = true;
        } else if k.eq_ignore_ascii_case("httponly") {
            http_only = true;
        } else if k.eq_ignore_ascii_case("samesite") {
            if v.eq_ignore_ascii_case("strict") {
                same_site = 1;
            } else if v.eq_ignore_ascii_case("none") {
                same_site = 2;
            } else {
                same_site = 0;
            }
        }
    }

    if secure && !parsed.is_https {
        return None;
    }

    Some(StoredCookie {
        name: name.to_owned(),
        value: value.to_owned(),
        domain,
        host_only,
        path,
        expires_unix_ms,
        secure,
        http_only,
        same_site,
        creation_seq: 0,
    })
}

/// Resolves a `Domain` attribute to the stored domain and whether only that host receives the
/// cookie; `None` rejects the cookie (RFC 6265 §5.3 steps 5 and 6).
fn cookie_scope(request_host_lower: &str, attribute: &str) -> Option<(String, bool)> {
    let domain = lowercase_key(attribute.trim().trim_start_matches('.'));
    if !domain_matches(request_host_lower, &domain, false) {
        return None;
    }
    // A cookie for `com` or `co.uk` would reach every site below it.
    let shared = domain.parse::<IpAddr>().is_err() && is_public_suffix(&domain);
    match shared {
        true if domain != request_host_lower => None,
        host_only => Some((domain, host_only)),
    }
}

fn is_public_suffix(domain: &str) -> bool {
    // Browsers store the cookies of WASM apps, so only the fallback rule is compiled in there.
    #[cfg(not(target_arch = "wasm32"))]
    let suffix = psl::suffix_str(domain);
    #[cfg(target_arch = "wasm32")]
    let suffix = domain.rsplit('.').next();
    suffix.is_none_or(|suffix| suffix == domain)
}

/// RFC 6265 §5.1.3 domain matching.
fn domain_matches(request_host_lower: &str, cookie_domain_lower: &str, host_only: bool) -> bool {
    if request_host_lower == cookie_domain_lower {
        return true;
    }
    if host_only {
        return false;
    }
    if request_host_lower.parse::<IpAddr>().is_ok() {
        return false;
    }
    request_host_lower.ends_with(cookie_domain_lower)
        && request_host_lower.len() > cookie_domain_lower.len()
        && request_host_lower.as_bytes()[request_host_lower.len() - cookie_domain_lower.len() - 1]
            == b'.'
}

/// RFC 6265 §5.1.4 default path calculation.
fn default_cookie_path(path_and_query: &str) -> String {
    let path = path_and_query.split('?').next().unwrap_or("/");
    if !path.starts_with('/') {
        return "/".to_owned();
    }
    match path.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(idx) => path[..idx].to_owned(),
    }
}

/// RFC 6265 §5.1.4 path matching.
fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    if request_path == cookie_path {
        return true;
    }
    if !request_path.starts_with(cookie_path) {
        return false;
    }
    cookie_path.ends_with('/') || request_path.as_bytes().get(cookie_path.len()) == Some(&b'/')
}
