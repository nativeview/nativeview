//! Cryptographic primitives for manifest verification, digest checks, and rollout bucketing.
//!
//! Uses `ring` (Ed25519), `nativeview-hash` (`xxh64` + `sha256_hex`), and
//! `nativeview-codec::base64` with zero external JSON or legacy hash crates.

use nativeview_codec::base64;
use nativeview_hash::{sha256_hex, xxh64};

use crate::error::UpdaterError;

/// Domain separation prefix for NativeView native release manifests (`latest.json`).
pub const NATIVE_MANIFEST_DOMAIN: &[u8] = b"nativeview-release-manifest-v1\0";

/// Domain separation prefix for NativeView signed WASM + asset OTA manifests (`ota-manifest.json`).
pub const OTA_MANIFEST_DOMAIN: &[u8] = b"nativeview-ota-manifest-v1\0";

/// Typed 32-byte raw Ed25519 verifying key bytes (`#[repr(transparent)]` over `[u8; 32]`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ed25519PublicKeyBytes(pub [u8; 32]);

impl Ed25519PublicKeyBytes {
    /// Returns the underlying 32-byte array.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> [u8; 32] {
        self.0
    }

    /// Borrows the underlying 32-byte slice.
    #[must_use]
    #[inline(always)]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl From<[u8; 32]> for Ed25519PublicKeyBytes {
    #[inline(always)]
    fn from(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl AsRef<[u8]> for Ed25519PublicKeyBytes {
    #[inline(always)]
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// Raw 32-byte Ed25519 verifying key tagged with a `key_id` for seamless multi-key rotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedPublicKey {
    /// Key identifier matched against manifest `key_id` (e.g. `"prod-2026-01"`).
    pub key_id: String,
    /// Raw 32-byte Ed25519 public key bytes.
    pub public_key: Ed25519PublicKeyBytes,
}

impl TrustedPublicKey {
    /// Constructs a [`TrustedPublicKey`] from a base64-encoded 32-byte Ed25519 public key.
    pub fn from_base64(key_id: impl Into<String>, pubkey_b64: &str) -> Result<Self, UpdaterError> {
        let decoded = base64::decode(pubkey_b64.trim()).map_err(|e| {
            UpdaterError::InvalidArg(format!("invalid base64 ed25519 public key: {e}"))
        })?;
        let key: [u8; 32] = decoded.try_into().map_err(|v: Vec<u8>| {
            UpdaterError::InvalidArg(format!(
                "ed25519 public key must be 32 bytes, got {}",
                v.len()
            ))
        })?;
        Ok(Self {
            key_id: key_id.into(),
            public_key: Ed25519PublicKeyBytes(key),
        })
    }
}

/// Verifies a base64-encoded 64-byte Ed25519 signature over `domain || payload` using a trusted
/// key set.
///
/// When `key_id` is `Some`, only trusted keys with that exact `key_id` are tried. When `key_id`
/// is `None`, all trusted keys are tried in order.
#[cfg(not(target_arch = "wasm32"))]
pub fn verify_ed25519_domain(
    keys: &[TrustedPublicKey],
    key_id: Option<&str>,
    domain: &[u8],
    payload: &[u8],
    signature_b64: &str,
) -> Result<(), UpdaterError> {
    use ring::signature::{ED25519, UnparsedPublicKey};

    if keys.is_empty() {
        return Err(UpdaterError::InvalidSignature(
            "no trusted Ed25519 public keys configured".into(),
        ));
    }
    let sig = base64::decode(signature_b64.trim())
        .map_err(|e| UpdaterError::InvalidSignature(format!("invalid base64 signature: {e}")))?;
    if sig.len() != 64 {
        return Err(UpdaterError::InvalidSignature(format!(
            "ed25519 signature must be 64 bytes, got {}",
            sig.len()
        )));
    }

    let mut msg = Vec::with_capacity(domain.len() + payload.len());
    msg.extend_from_slice(domain);
    msg.extend_from_slice(payload);

    let mut matched_key_id = false;
    for k in keys {
        if let Some(wanted) = key_id
            && k.key_id != wanted
        {
            continue;
        }
        matched_key_id = true;
        let verifier = UnparsedPublicKey::new(&ED25519, k.public_key.as_bytes());
        if verifier.verify(&msg, &sig).is_ok() {
            return Ok(());
        }
    }

    if let Some(wanted) = key_id
        && !matched_key_id
    {
        return Err(UpdaterError::InvalidSignature(format!(
            "unknown key_id `{wanted}`"
        )));
    }
    Err(UpdaterError::InvalidSignature(
        "ed25519 signature verification failed".into(),
    ))
}

/// On `wasm32`, native `ring` verification is unavailable; browser hosts rely on TLS + SRI / SW.
#[cfg(target_arch = "wasm32")]
pub fn verify_ed25519_domain(
    _keys: &[TrustedPublicKey],
    _key_id: Option<&str>,
    _domain: &[u8],
    _payload: &[u8],
    _signature_b64: &str,
) -> Result<(), UpdaterError> {
    Err(UpdaterError::Unsupported(
        "Ed25519 manifest verification is unavailable on wasm32".into(),
    ))
}

/// Signs `domain || payload` with a 32-byte Ed25519 seed (PKCS#8-free seed constructor) and returns
/// standard base64 of the 64-byte signature.
#[cfg(not(target_arch = "wasm32"))]
pub fn sign_ed25519_domain_from_seed(
    seed: &[u8; 32],
    domain: &[u8],
    payload: &[u8],
) -> Result<(String, [u8; 32]), UpdaterError> {
    use ring::signature::{Ed25519KeyPair, KeyPair};

    let kp = Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| {
        UpdaterError::InvalidArg("failed to construct Ed25519 keypair from seed".into())
    })?;
    let mut msg = Vec::with_capacity(domain.len() + payload.len());
    msg.extend_from_slice(domain);
    msg.extend_from_slice(payload);
    let sig = kp.sign(&msg);
    let mut sig_b64 = String::new();
    base64::encode_into(sig.as_ref(), &mut sig_b64);
    let pub_bytes: [u8; 32] = kp
        .public_key()
        .as_ref()
        .try_into()
        .map_err(|_| UpdaterError::StateError("unexpected Ed25519 public key length".into()))?;
    Ok((sig_b64, pub_bytes))
}

/// Computes the lowercase 64-char hex SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex_bytes(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

/// `raw` without the space around it, in lower case.
#[expect(clippy::disallowed_methods, reason = "the digest is kept in lower case")]
pub(crate) fn normalize_hex_lower(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

fn is_ascii_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Verifies that `bytes` matches `expected_hex` (strict 64-char lowercase/case-insensitive hex).
pub fn verify_sha256_bytes(bytes: &[u8], expected_hex: &str) -> Result<(), UpdaterError> {
    let trimmed = expected_hex.trim();
    if !is_ascii_sha256_hex(trimmed) {
        return Err(UpdaterError::InvalidArg(format!(
            "invalid sha256 hex digest `{expected_hex}`"
        )));
    }
    let actual = sha256_hex(bytes);
    if !actual.eq_ignore_ascii_case(trimmed) {
        return Err(UpdaterError::HashMismatch {
            expected: normalize_hex_lower(trimmed),
            actual,
        });
    }
    Ok(())
}

/// Streams a file from disk to compute its lowercase hex SHA-256 digest without loading it into RAM.
#[cfg(not(target_arch = "wasm32"))]
pub fn sha256_hex_file(path: &std::path::Path) -> Result<String, UpdaterError> {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(nativeview_hash::hex_lower(digest.as_slice()))
}

/// Verifies a file on disk against `expected_hex`.
#[cfg(not(target_arch = "wasm32"))]
pub fn verify_sha256_file(path: &std::path::Path, expected_hex: &str) -> Result<(), UpdaterError> {
    let trimmed = expected_hex.trim();
    if !is_ascii_sha256_hex(trimmed) {
        return Err(UpdaterError::InvalidArg(format!(
            "invalid sha256 hex digest `{expected_hex}`"
        )));
    }
    let actual = sha256_hex_file(path)?;
    if !actual.eq_ignore_ascii_case(trimmed) {
        return Err(UpdaterError::HashMismatch {
            expected: normalize_hex_lower(trimmed),
            actual,
        });
    }
    Ok(())
}

/// Deterministic per-install rollout bucketing in `0..100` using `nativeview_hash::xxh64`.
///
/// Buckets are stable per `(install_id, release_key)` so a device never oscillates in and out of
/// a staged rollout, while different releases independently permute the population.
#[must_use]
pub fn rollout_bucket(install_id: &str, release_key: &str) -> u8 {
    let mut h = nativeview_hash::Xxh64Hasher::new(0x4E56_524F_4C4C_3031);
    h.update(install_id.as_bytes());
    h.update(b":");
    h.update(release_key.as_bytes());
    (h.digest() % 100) as u8
}

/// Returns `true` when `install_id` is included in a `rollout_percent` (`0..=100`) rollout for
/// `release_key`.
#[must_use]
pub fn in_rollout(install_id: &str, release_key: &str, rollout_percent: u8) -> bool {
    if rollout_percent >= 100 {
        return true;
    }
    if rollout_percent == 0 {
        return false;
    }
    rollout_bucket(install_id, release_key) < rollout_percent
}

/// Verifies a raw base64-encoded 64-byte Ed25519 signature over `payload` (empty domain prefix,
/// used by Sparkle 2 and Tauri raw Ed25519 payload signatures).
pub fn verify_ed25519_raw(
    keys: &[TrustedPublicKey],
    payload: &[u8],
    signature_b64: &str,
) -> Result<(), UpdaterError> {
    verify_ed25519_domain(keys, None, b"", payload, signature_b64)
}

/// Signs raw `payload` bytes (empty domain prefix) with a 32-byte Ed25519 seed and returns
/// `(signature_b64, public_key)`.
#[cfg(not(target_arch = "wasm32"))]
pub fn sign_ed25519_raw_from_seed(
    seed: &[u8; 32],
    payload: &[u8],
) -> Result<(String, [u8; 32]), UpdaterError> {
    sign_ed25519_domain_from_seed(seed, b"", payload)
}

/// Validates an update download, WASM, asset, or store fallback URL.
///
/// Enforces `https://` for all remote URLs, permitting `http://` strictly for loopback hosts
/// (`127.0.0.1`, `localhost`, `[::1]`) used in local integration tests. Rejects `file://`,
/// `javascript:`, `data:`, non-loopback `http://`, userinfo `@` bypasses, and control characters.
pub fn validate_update_url(field: &str, raw: &str) -> Result<(), UpdaterError> {
    if raw.is_empty()
        || raw.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err(UpdaterError::InvalidArg(format!(
            "invalid URL in `{field}`: `{raw}`"
        )));
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return Err(UpdaterError::InvalidArg(format!(
            "disallowed URL scheme in `{field}`: `{raw}`"
        )));
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return Err(UpdaterError::InvalidArg(format!(
            "invalid URL authority in `{field}`: `{raw}`"
        )));
    }

    if scheme.eq_ignore_ascii_case("https") {
        let host = extract_authority_host(authority).ok_or_else(|| {
            UpdaterError::InvalidArg(format!("invalid host in `{field}`: `{raw}`"))
        })?;
        if host.is_empty() {
            return Err(UpdaterError::InvalidArg(format!(
                "empty host in `{field}`: `{raw}`"
            )));
        }
        return Ok(());
    }

    if scheme.eq_ignore_ascii_case("http") {
        let host = extract_authority_host(authority).ok_or_else(|| {
            UpdaterError::InvalidArg(format!("invalid loopback host in `{field}`: `{raw}`"))
        })?;
        if host == "127.0.0.1"
            || host.eq_ignore_ascii_case("localhost")
            || host == "[::1]"
        {
            return Ok(());
        }
    }

    Err(UpdaterError::InvalidArg(format!(
        "disallowed URL scheme or non-loopback http in `{field}`: `{raw}`"
    )))
}

fn extract_authority_host(authority: &str) -> Option<&str> {
    if authority.starts_with('[') {
        let close = authority.find(']')?;
        let host = &authority[..=close];
        let tail = &authority[close + 1..];
        if tail.is_empty() {
            Some(host)
        } else {
            let port = tail.strip_prefix(':')?;
            (!port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())).then_some(host)
        }
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        if host.is_empty() || host.contains(':') || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            None
        } else {
            Some(host)
        }
    } else {
        Some(authority)
    }
}

/// Computes a stable short hex identifier for an arbitrary string using `xxh64`.
#[must_use]
pub fn stable_id_hex(input: &str) -> String {
    format!("{:016x}", xxh64(input.as_bytes(), 0))
}
