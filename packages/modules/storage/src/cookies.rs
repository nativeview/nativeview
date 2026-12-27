//! Typed cookie API (`CookieBackend`, `CookieOptions`, `SameSite`) with strict RFC 6265
//! validation, percent-encoding, `Set-Cookie` serialization, `Cookie` header parsing, and a
//! per-origin native [`CookieJar`] fallback.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::StorageError;

/// Maximum serialized byte size of a single cookie (RFC 6265 §6.1: 4096 octets).
pub const MAX_COOKIE_BYTES: usize = 4096;
/// Default maximum number of stored cookies per origin in [`CookieJar`].
pub const DEFAULT_MAX_COOKIES_PER_ORIGIN: usize = 150;

/// RFC 6265bis `SameSite` attribute policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

impl SameSite {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "Strict",
            Self::Lax => "Lax",
            Self::None => "None",
        }
    }
}

/// Typed options controlling cookie scope, lifetime, and transport security.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CookieOptions {
    pub path: Option<String>,
    pub domain: Option<String>,
    pub max_age_secs: Option<i64>,
    pub expires_unix_secs: Option<i64>,
    pub secure: bool,
    pub same_site: Option<SameSite>,
    pub partitioned: bool,
}

impl CookieOptions {
    /// Creates default cookie options scoped to `Path=/` with `SameSite=Lax`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            path: Some("/".to_owned()),
            domain: None,
            max_age_secs: None,
            expires_unix_secs: None,
            secure: false,
            same_site: Some(SameSite::Lax),
            partitioned: false,
        }
    }

    #[must_use]
    pub fn with_path(mut self, path: impl Into<String>) -> Self { self.path = Some(path.into()); self }
    #[must_use]
    pub fn with_domain(mut self, domain: impl Into<String>) -> Self { self.domain = Some(domain.into()); self }
    #[must_use]
    pub const fn with_max_age(mut self, secs: i64) -> Self { self.max_age_secs = Some(secs); self }
    #[must_use]
    pub const fn with_expires(mut self, unix_secs: i64) -> Self { self.expires_unix_secs = Some(unix_secs); self }
    #[must_use]
    pub const fn with_secure(mut self, secure: bool) -> Self { self.secure = secure; self }
    #[must_use]
    pub const fn with_same_site(mut self, same_site: SameSite) -> Self { self.same_site = Some(same_site); self }
    #[must_use]
    pub const fn with_partitioned(mut self, partitioned: bool) -> Self { self.partitioned = partitioned; self }
}

#[inline]
fn is_cookie_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(b, b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

/// Validates an RFC 6265 cookie name (non-empty token with zero separators or control chars).
pub fn validate_cookie_name(name: &str) -> Result<(), StorageError> {
    if name.is_empty() || name.len() > MAX_COOKIE_BYTES {
        return Err(StorageError::InvalidArg("cookie name must be non-empty and within 4096 bytes".into()));
    }
    if !name.bytes().all(is_cookie_name_byte) {
        return Err(StorageError::InvalidArg(format!("cookie name '{name}' contains invalid RFC 6265 token characters")));
    }
    Ok(())
}

/// Validates cookie attributes (`Path`, `Domain`, `SameSite`, `Partitioned`).
pub fn validate_cookie_options(options: &CookieOptions) -> Result<(), StorageError> {
    if let Some(ref path) = options.path
        && (path.is_empty() || !path.starts_with('/') || path.bytes().any(|b| b < 0x20 || b == 0x7F || b == b';'))
    {
        return Err(StorageError::InvalidArg("cookie Path must start with '/' and contain no control characters or ';'".into()));
    }
    if let Some(ref domain) = options.domain {
        let trimmed = domain.strip_prefix('.').unwrap_or(domain);
        if trimmed.is_empty()
            || trimmed.starts_with('.')
            || trimmed.ends_with('.')
            || trimmed.contains("..")
            || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        {
            return Err(StorageError::InvalidArg("cookie Domain must be a valid ASCII hostname".into()));
        }
    }
    if options.same_site == Some(SameSite::None) && !options.secure {
        return Err(StorageError::InvalidArg("SameSite=None requires Secure=true".into()));
    }
    if options.partitioned {
        if !options.secure {
            return Err(StorageError::InvalidArg("Partitioned cookie requires Secure=true".into()));
        }
        if options.path.as_deref() != Some("/") {
            return Err(StorageError::InvalidArg("Partitioned cookie requires Path=/".into()));
        }
    }
    Ok(())
}

#[inline]
fn is_unencoded_cookie_octet(b: u8) -> bool {
    matches!(b, 0x21 | 0x23..=0x24 | 0x26..=0x2B | 0x2D..=0x3A | 0x3C..=0x5B | 0x5D..=0x7E)
}

/// Percent-encodes arbitrary UTF-8 into a safe RFC 6265 cookie value.
#[must_use]
pub fn encode_cookie_value(raw: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(raw.len());
    for &b in raw.as_bytes() {
        if is_unencoded_cookie_octet(b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

/// Decodes a percent-encoded cookie value back into UTF-8.
#[must_use]
pub fn decode_cookie_value(encoded: &str) -> String {
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Formats a UTC Unix timestamp in seconds as an IMF-fixdate HTTP date string for `Expires=`.
#[must_use]
pub fn format_http_date(unix_secs: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let clamped = unix_secs.max(0);
    let days_since_epoch = clamped / 86_400;
    let secs_of_day = clamped % 86_400;
    let (hour, minute, second) = (secs_of_day / 3600, (secs_of_day % 3600) / 60, secs_of_day % 60);
    let wday = DAYS[(days_since_epoch % 7) as usize];
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{wday}, {day:02} {} {year:04} {hour:02}:{minute:02}:{second:02} GMT", MONTHS[(month - 1) as usize])
}

/// Serializes a validated `Set-Cookie` assignment string suitable for `document.cookie = ...`.
pub fn serialize_set_cookie(name: &str, value: &str, options: &CookieOptions) -> Result<String, StorageError> {
    validate_cookie_name(name)?;
    validate_cookie_options(options)?;
    let encoded_val = encode_cookie_value(value);
    let mut out = String::with_capacity(name.len() + encoded_val.len() + 64);
    out.push_str(name);
    out.push('=');
    out.push_str(&encoded_val);
    if let Some(ref path) = options.path {
        out.push_str("; Path=");
        out.push_str(path);
    }
    if let Some(ref domain) = options.domain {
        out.push_str("; Domain=");
        out.push_str(domain);
    }
    if let Some(max_age) = options.max_age_secs {
        out.push_str("; Max-Age=");
        out.push_str(&max_age.to_string());
    }
    if let Some(expires) = options.expires_unix_secs {
        out.push_str("; Expires=");
        out.push_str(&format_http_date(expires));
    }
    if let Some(same_site) = options.same_site {
        out.push_str("; SameSite=");
        out.push_str(same_site.as_str());
    }
    if options.secure { out.push_str("; Secure"); }
    if options.partitioned { out.push_str("; Partitioned"); }
    if out.len() > MAX_COOKIE_BYTES {
        return Err(StorageError::QuotaExceeded(format!("serialized cookie exceeds {MAX_COOKIE_BYTES} byte limit ({} bytes)", out.len())));
    }
    Ok(out)
}

/// Parses a `document.cookie` / HTTP `Cookie` header string into `(name, decoded_value)` pairs.
#[must_use]
pub fn parse_cookie_header(header: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for segment in header.split(';') {
        let trimmed = segment.trim();
        let Some((raw_name, raw_val)) = trimmed.split_once('=') else { continue };
        let name = raw_name.trim();
        if !name.is_empty() {
            out.push((name.to_owned(), decode_cookie_value(raw_val.trim())));
        }
    }
    out
}

/// Cross-platform cookie storage trait implemented by browser `document.cookie` on Web and
/// [`CookieJar`] natively.
pub trait CookieBackend: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<String>, StorageError>;
    fn set(&self, name: &str, value: &str, options: &CookieOptions) -> Result<(), StorageError>;
    fn delete(&self, name: &str, options: &CookieOptions) -> Result<(), StorageError>;
    fn list(&self) -> Result<Vec<(String, String)>, StorageError>;
    fn clear_all(&self) -> Result<(), StorageError>;
}

/// Origin context (`scheme`, `host`, `path`) used by [`CookieJar`] for RFC 6265 matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieOrigin {
    pub secure: bool,
    pub host: String,
    pub path: String,
}

impl Default for CookieOrigin {
    fn default() -> Self {
        Self { secure: true, host: "app.local".to_owned(), path: "/".to_owned() }
    }
}

impl CookieOrigin {
    #[must_use]
    pub fn new(secure: bool, host: impl Into<String>, path: impl Into<String>) -> Self {
        let path_str = path.into();
        let normalized_path = if path_str.starts_with('/') { path_str } else { format!("/{path_str}") };
        let mut normalized_host = host.into();
        normalized_host.make_ascii_lowercase();
        Self { secure, host: normalized_host, path: normalized_path }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CookieKey {
    name: String,
    domain: String,
    path: String,
}

#[derive(Debug, Clone)]
struct StoredCookie {
    value: String,
    expires_at: Option<i64>,
    secure: bool,
    host_only: bool,
}

struct CookieJarState {
    origin: CookieOrigin,
    cookies: BTreeMap<CookieKey, StoredCookie>,
    max_cookies: usize,
    clock_override: Option<i64>,
    unavailable: Option<String>,
}

impl CookieJarState {
    fn now_secs(&self) -> i64 {
        self.clock_override.unwrap_or_else(|| {
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
        })
    }

    fn check_available(&self) -> Result<(), StorageError> {
        if let Some(reason) = &self.unavailable {
            return Err(StorageError::Unavailable(reason.clone()));
        }
        Ok(())
    }

    fn purge_expired(&mut self) {
        let now = self.now_secs();
        self.cookies.retain(|_, c| c.expires_at.is_none_or(|exp| exp > now));
    }

    fn matches_origin(&self, key: &CookieKey, cookie: &StoredCookie) -> bool {
        if cookie.secure && !self.origin.secure {
            return false;
        }
        let domain_ok = if cookie.host_only {
            self.origin.host == key.domain
        } else {
            domain_matches(&self.origin.host, &key.domain)
        };
        domain_ok && cookie_path_matches(&self.origin.path, &key.path)
    }
}

fn normalize_ascii_domain(raw: &str) -> String {
    let mut s = raw.strip_prefix('.').unwrap_or(raw).to_owned();
    s.make_ascii_lowercase();
    s
}

fn domain_matches(host: &str, cookie_domain: &str) -> bool {
    let d = cookie_domain.strip_prefix('.').unwrap_or(cookie_domain);
    host == d || (host.len() > d.len() && host.ends_with(d) && host.as_bytes()[host.len() - d.len() - 1] == b'.')
}

/// Returns `true` when `request_path` path-matches `cookie_path` per RFC 6265 §5.1.4.
#[must_use]
pub fn cookie_path_matches(request_path: &str, cookie_path: &str) -> bool {
    request_path == cookie_path
        || (request_path.starts_with(cookie_path)
            && (cookie_path.ends_with('/') || request_path.as_bytes().get(cookie_path.len()) == Some(&b'/')))
}

/// Derives the RFC 6265 §5.1.4 default cookie path from a request URI path.
fn default_cookie_path(request_path: &str) -> String {
    if !request_path.starts_with('/') {
        return "/".to_owned();
    }
    match request_path.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(idx) => request_path[..idx].to_owned(),
    }
}

/// Thread-safe RFC 6265 per-origin cookie jar for native hosts and deterministic unit tests.
pub struct CookieJar {
    state: Mutex<CookieJarState>,
}

impl Default for CookieJar {
    fn default() -> Self {
        Self::new(CookieOrigin::default())
    }
}

impl CookieJar {
    #[must_use]
    pub fn new(origin: CookieOrigin) -> Self {
        Self {
            state: Mutex::new(CookieJarState {
                origin,
                cookies: BTreeMap::new(),
                max_cookies: DEFAULT_MAX_COOKIES_PER_ORIGIN,
                clock_override: None,
                unavailable: None,
            }),
        }
    }

    pub fn set_origin(&self, origin: CookieOrigin) { self.lock().origin = origin; }
    pub fn set_max_cookies(&self, max_cookies: usize) { self.lock().max_cookies = max_cookies; }
    pub fn set_clock_secs(&self, unix_secs: Option<i64>) { self.lock().clock_override = unix_secs; }
    pub fn set_unavailable(&self, reason: Option<String>) { self.lock().unavailable = reason; }

    pub fn advance_secs(&self, delta_secs: i64) {
        let mut guard = self.lock();
        let now = guard.now_secs();
        guard.clock_override = Some(now.saturating_add(delta_secs));
    }

    pub fn cookie_header(&self) -> Result<String, StorageError> {
        let pairs = self.list()?;
        let mut out = String::new();
        for (i, (k, v)) in pairs.into_iter().enumerate() {
            if i > 0 { out.push_str("; "); }
            out.push_str(&k);
            out.push('=');
            out.push_str(&encode_cookie_value(&v));
        }
        Ok(out)
    }

    fn lock(&self) -> MutexGuard<'_, CookieJarState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl CookieBackend for CookieJar {
    fn get(&self, name: &str) -> Result<Option<String>, StorageError> {
        validate_cookie_name(name)?;
        let mut guard = self.lock();
        guard.check_available()?;
        guard.purge_expired();
        Ok(guard
            .cookies
            .iter()
            .filter(|(k, c)| k.name == name && guard.matches_origin(k, c))
            .max_by_key(|(k, _)| k.path.len())
            .map(|(_, c)| c.value.clone()))
    }

    fn set(&self, name: &str, value: &str, options: &CookieOptions) -> Result<(), StorageError> {
        let _ = serialize_set_cookie(name, value, options)?;
        let mut guard = self.lock();
        guard.check_available()?;
        guard.purge_expired();
        if options.secure && !guard.origin.secure {
            return Err(StorageError::Unavailable("cannot set Secure cookie on an insecure origin".into()));
        }
        let (domain, host_only) = match &options.domain {
            Some(d) => {
                let norm = normalize_ascii_domain(d);
                if !domain_matches(&guard.origin.host, &norm) {
                    return Err(StorageError::InvalidArg(format!("cookie domain '{d}' does not match origin host '{}'", guard.origin.host)));
                }
                (norm, false)
            }
            None => (guard.origin.host.clone(), true),
        };
        let path = options.path.clone().unwrap_or_else(|| default_cookie_path(&guard.origin.path));
        let now = guard.now_secs();
        let expires_at = options.max_age_secs.map(|m| now.saturating_add(m)).or(options.expires_unix_secs);
        let key = CookieKey { name: name.to_owned(), domain, path };
        if expires_at.is_some_and(|exp| exp <= now) {
            guard.cookies.remove(&key);
            return Ok(());
        }
        if !guard.cookies.contains_key(&key) && guard.cookies.len() >= guard.max_cookies {
            return Err(StorageError::QuotaExceeded(format!("cookie jar limit reached ({} cookies)", guard.max_cookies)));
        }
        guard.cookies.insert(key, StoredCookie { value: value.to_owned(), expires_at, secure: options.secure, host_only });
        Ok(())
    }

    fn delete(&self, name: &str, options: &CookieOptions) -> Result<(), StorageError> {
        validate_cookie_name(name)?;
        validate_cookie_options(options)?;
        let mut guard = self.lock();
        guard.check_available()?;
        guard.purge_expired();
        if options.secure && !guard.origin.secure {
            return Err(StorageError::Unavailable("cannot delete Secure cookie on an insecure origin".into()));
        }
        let domain = match &options.domain {
            Some(d) => {
                let norm = normalize_ascii_domain(d);
                if !domain_matches(&guard.origin.host, &norm) {
                    return Err(StorageError::InvalidArg(format!("cookie domain '{d}' does not match origin host '{}'", guard.origin.host)));
                }
                norm
            }
            None => guard.origin.host.clone(),
        };
        let path = options.path.clone().unwrap_or_else(|| default_cookie_path(&guard.origin.path));
        guard.cookies.remove(&CookieKey { name: name.to_owned(), domain, path });
        Ok(())
    }

    fn list(&self) -> Result<Vec<(String, String)>, StorageError> {
        let mut guard = self.lock();
        guard.check_available()?;
        guard.purge_expired();
        let mut matched: Vec<(&CookieKey, &StoredCookie)> = guard.cookies.iter().filter(|(k, c)| guard.matches_origin(k, c)).collect();
        matched.sort_by(|(a, _), (b, _)| b.path.len().cmp(&a.path.len()).then(a.name.cmp(&b.name)));
        Ok(matched.into_iter().map(|(k, c)| (k.name.clone(), c.value.clone())).collect())
    }

    fn clear_all(&self) -> Result<(), StorageError> {
        let mut guard = self.lock();
        guard.check_available()?;
        let keys: Vec<CookieKey> = guard.cookies.iter().filter(|(k, c)| guard.matches_origin(k, c)).map(|(k, _)| k.clone()).collect();
        for key in keys { guard.cookies.remove(&key); }
        Ok(())
    }
}
