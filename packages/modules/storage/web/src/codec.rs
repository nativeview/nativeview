//! Deterministic, order- and prefix-preserving key/value encoding for browser `localStorage`.
//!
//! - Keys use `<prefix><namespace>:<lowercase-hex(key)>`. Because validated namespaces contain
//!   only `[A-Za-z0-9._-]` (no `:`) and lowercase hex maps every byte `0x00..=0xFF` monotonically
//!   to two ASCII characters, both prefix matching and lexicographical ordering of encoded keys
//!   match raw byte keys identically while staying 100% ASCII-safe for UTF-16 `localStorage`.
//! - Values use `v1:<RFC-4648 standard base64>` so empty binary values (`b""`) encode to `"v1:"`
//!   and corrupt / foreign entries are detected strictly.

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use nativeview_storage::{
    validate_key, validate_namespace, validate_value, StorageError, MAX_KEY_LEN, MAX_VALUE_LEN,
};

/// Default key prefix scoping all `nativeview-storage-web` entries inside `window.localStorage`.
pub const DEFAULT_STORAGE_KEY_PREFIX: &str = "nv:kv:v1:";

/// Version tag prepended to every base64-encoded binary payload.
pub const VALUE_ENVELOPE_PREFIX: &str = "v1:";

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Builds the `<prefix><namespace>:` scope prefix for `namespace`.
pub fn encode_namespace_prefix(prefix: &str, namespace: &str) -> Result<String, StorageError> {
    validate_namespace(namespace)?;
    let mut out = String::with_capacity(prefix.len() + namespace.len() + 1);
    out.push_str(prefix);
    out.push_str(namespace);
    out.push(':');
    Ok(out)
}

/// Encodes `(namespace, key)` into a `localStorage` key string.
pub fn encode_storage_key(
    prefix: &str,
    namespace: &str,
    key: &[u8],
) -> Result<String, StorageError> {
    validate_namespace(namespace)?;
    validate_key(key)?;
    let mut out = String::with_capacity(prefix.len() + namespace.len() + 1 + key.len() * 2);
    out.push_str(prefix);
    out.push_str(namespace);
    out.push(':');
    append_hex(&mut out, key);
    Ok(out)
}

/// Encodes `(namespace, key_prefix)` into a `localStorage` scan prefix string.
pub fn encode_scan_prefix(
    prefix: &str,
    namespace: &str,
    key_prefix: &[u8],
) -> Result<String, StorageError> {
    validate_namespace(namespace)?;
    if key_prefix.len() > MAX_KEY_LEN {
        return Err(StorageError::InvalidArg(
            "storage prefix exceeds MAX_KEY_LEN".into(),
        ));
    }
    let mut out = String::with_capacity(prefix.len() + namespace.len() + 1 + key_prefix.len() * 2);
    out.push_str(prefix);
    out.push_str(namespace);
    out.push(':');
    append_hex(&mut out, key_prefix);
    Ok(out)
}

/// Decodes a `localStorage` key belonging to `(prefix, namespace)` back into raw key bytes.
///
/// Returns `None` if `full_key` does not belong to this `(prefix, namespace)` or contains
/// malformed / empty hex.
#[must_use]
pub fn decode_storage_key(prefix: &str, namespace: &str, full_key: &str) -> Option<Vec<u8>> {
    let rest = full_key.strip_prefix(prefix)?;
    let rest = rest.strip_prefix(namespace)?;
    let hex = rest.strip_prefix(':')?;
    if hex.is_empty() || !hex.len().is_multiple_of(2) || hex.len() / 2 > MAX_KEY_LEN {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        let hi = decode_hex_nibble(bytes[i])?;
        let lo = decode_hex_nibble(bytes[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Some(out)
}

/// Encodes a binary value slice into a versioned base64 string for `localStorage`.
pub fn encode_storage_value(value: &[u8]) -> Result<String, StorageError> {
    validate_value(value)?;
    let b64_len = value.len().div_ceil(3).saturating_mul(4);
    let mut out = String::with_capacity(VALUE_ENVELOPE_PREFIX.len() + b64_len);
    out.push_str(VALUE_ENVELOPE_PREFIX);
    BASE64_STANDARD.encode_string(value, &mut out);
    Ok(out)
}

/// Decodes a versioned base64 string stored in `localStorage` back into raw bytes.
pub fn decode_storage_value(raw: &str) -> Result<Vec<u8>, StorageError> {
    let Some(b64) = raw.strip_prefix(VALUE_ENVELOPE_PREFIX) else {
        return Err(StorageError::Corrupt(
            "browser storage value missing 'v1:' envelope prefix".into(),
        ));
    };
    let bytes = BASE64_STANDARD
        .decode(b64)
        .map_err(|err| StorageError::Corrupt(format!("invalid base64 value payload: {err}")))?;
    if bytes.len() > MAX_VALUE_LEN {
        return Err(StorageError::Corrupt(format!(
            "decoded browser storage value exceeds MAX_VALUE_LEN ({MAX_VALUE_LEN})"
        )));
    }
    Ok(bytes)
}

#[inline]
fn append_hex(out: &mut String, bytes: &[u8]) {
    for &b in bytes {
        out.push(HEX_DIGITS[(b >> 4) as usize] as char);
        out.push(HEX_DIGITS[(b & 0x0f) as usize] as char);
    }
}

#[inline]
fn decode_hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}
