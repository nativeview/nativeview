//! Pure-Rust cryptographic primitives backed by `ring`, `base64`, and `nativeview-hash`
//! (zero external `openssl` CLI dependency).
//!
//! Provides:
//! - Ed25519 key generation, signing, verification, and domain-separated envelope signing.
//! - ES256 (P-256) JWT minting for Apple App Store Connect `.p8` PKCS#8 keys.
//! - RS256 (RSA) JWT minting for Google Play service account keys.
//! - AWS Signature Version 4 (`AWS4-HMAC-SHA256`) request signing for S3 and Cloudflare R2.
//! - Constant-memory streaming file SHA-256 hex digest computation.

use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use nativeview_hash::{hex_lower, sha256_hex};
use ring::digest::{Context, SHA256};
use ring::rand::SystemRandom;
use ring::signature::{
    EcdsaKeyPair, Ed25519KeyPair, KeyPair, RsaKeyPair, UnparsedPublicKey,
    ECDSA_P256_SHA256_FIXED_SIGNING, ED25519, RSA_PKCS1_SHA256,
};
use serde_json::json;

pub use super::sigv4::{format_amz_date, sign_aws_sigv4, AwsSigV4Headers, AwsSigV4Params};

/// Domain separation prefix for NativeView native release manifests (`latest.json`).
///
/// Must match `nativeview_updater::crypto::NATIVE_MANIFEST_DOMAIN` byte-for-byte.
pub const NATIVE_MANIFEST_DOMAIN: &[u8] = b"nativeview-release-manifest-v1\0";

/// Domain separation prefix for NativeView signed WASM + asset OTA manifests (`ota-manifest.json`).
///
/// Must match `nativeview_updater::crypto::OTA_MANIFEST_DOMAIN` byte-for-byte.
pub const OTA_MANIFEST_DOMAIN: &[u8] = b"nativeview-ota-manifest-v1\0";

/// Errors returned by release cryptographic operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoError {
    /// Filesystem or stream I/O failure.
    Io(String),
    /// Malformed PEM, DER, base64, or key material.
    InvalidKey(String),
    /// Invalid signature format or cryptographic verification failure.
    InvalidSignature(String),
    /// Invalid input parameter (e.g. empty domain, invalid URL, or malformed timestamp).
    InvalidInput(String),
    /// Signing or RNG failure inside `ring`.
    SigningFailed(String),
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "crypto I/O error: {msg}"),
            Self::InvalidKey(msg) => write!(f, "invalid cryptographic key: {msg}"),
            Self::InvalidSignature(msg) => write!(f, "signature verification failed: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid cryptographic input: {msg}"),
            Self::SigningFailed(msg) => write!(f, "signing failed: {msg}"),
        }
    }
}

impl std::error::Error for CryptoError {}

/// Generated Ed25519 release signing keypair material.
#[derive(Clone, PartialEq, Eq)]
pub struct Ed25519KeypairMaterial {
    /// Raw PKCS#8 v2 DER private key bytes.
    pub pkcs8_der: Vec<u8>,
    /// PEM-encoded PKCS#8 private key (`-----BEGIN PRIVATE KEY-----`).
    pub pkcs8_pem: String,
    /// Raw 32-byte Ed25519 public key.
    pub public_key_bytes: [u8; 32],
    /// Standard base64 encoding of [`Self::public_key_bytes`].
    pub public_key_base64: String,
    /// Deterministic 16-hex-char key identifier (`sha256(public_key_bytes)[..16]`).
    pub key_id: String,
}

impl fmt::Debug for Ed25519KeypairMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ed25519KeypairMaterial")
            .field("key_id", &self.key_id)
            .field("public_key_base64", &self.public_key_base64)
            .field("pkcs8_der", &"<redacted>")
            .field("pkcs8_pem", &"<redacted>")
            .finish()
    }
}

/// Encodes raw DER bytes as a standard 64-column PEM block.
#[must_use]
pub fn encode_pem_block(label: &str, der: &[u8]) -> String {
    let encoded = STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in encoded.as_bytes().chunks(64) {
        if let Ok(line) = std::str::from_utf8(chunk) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

/// Decodes the first PEM block matching any label in `expected_labels`, returning `(label, der)`.
pub fn decode_pem_block(
    pem: &str,
    expected_labels: &[&str],
) -> Result<(String, Vec<u8>), CryptoError> {
    let mut active_label: Option<String> = None;
    let mut b64 = String::new();

    for raw_line in pem.lines() {
        let line = raw_line.trim();
        if active_label.is_none() {
            if let Some(rest) = line.strip_prefix("-----BEGIN ")
                && let Some(label) = rest.strip_suffix("-----")
                && (expected_labels.is_empty() || expected_labels.contains(&label))
            {
                active_label = Some(label.to_owned());
            }
        } else if let Some(ref label) = active_label {
            let end_marker = format!("-----END {label}-----");
            if line == end_marker {
                let der = STANDARD.decode(&b64).map_err(|e| {
                    CryptoError::InvalidKey(format!("invalid base64 inside PEM '{label}': {e}"))
                })?;
                return Ok((label.clone(), der));
            }
            if !line.is_empty() {
                b64.push_str(line);
            }
        }
    }

    Err(CryptoError::InvalidKey(format!(
        "missing PEM block (expected one of: {})",
        expected_labels.join(", ")
    )))
}

/// Generates a fresh Ed25519 keypair using OS CSPRNG (`ring::rand::SystemRandom`).
pub fn generate_ed25519_keypair() -> Result<Ed25519KeypairMaterial, CryptoError> {
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng)
        .map_err(|_| CryptoError::SigningFailed("failed to generate Ed25519 keypair".to_owned()))?;
    let key_pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref())
        .map_err(|_| CryptoError::InvalidKey("generated PKCS#8 Ed25519 key invalid".to_owned()))?;

    let pub_slice = key_pair.public_key().as_ref();
    let public_key_bytes: [u8; 32] = pub_slice.try_into().map_err(|_| {
        CryptoError::InvalidKey(format!(
            "unexpected Ed25519 public key length: {} bytes",
            pub_slice.len()
        ))
    })?;
    let public_key_base64 = STANDARD.encode(public_key_bytes);
    let key_id = sha256_hex(&public_key_bytes)[..16].to_owned();
    let pkcs8_der = pkcs8.as_ref().to_vec();
    let pkcs8_pem = encode_pem_block("PRIVATE KEY", &pkcs8_der);

    Ok(Ed25519KeypairMaterial {
        pkcs8_der,
        pkcs8_pem,
        public_key_bytes,
        public_key_base64,
        key_id,
    })
}

fn load_ed25519_keypair(private_key_pem_or_der: &[u8]) -> Result<Ed25519KeyPair, CryptoError> {
    let der = if let Ok(text) = std::str::from_utf8(private_key_pem_or_der)
        && text.contains("-----BEGIN ")
    {
        decode_pem_block(text, &["PRIVATE KEY"])?.1
    } else {
        private_key_pem_or_der.to_vec()
    };

    Ed25519KeyPair::from_pkcs8(&der)
        .or_else(|_| Ed25519KeyPair::from_pkcs8_maybe_unchecked(&der))
        .map_err(|_| {
            CryptoError::InvalidKey(
                "failed to parse Ed25519 PKCS#8 private key (expected unencrypted PKCS#8 PEM or DER)"
                    .to_owned(),
            )
        })
}

/// Derives `(public_key_bytes, public_key_base64, key_id)` from an Ed25519 PKCS#8 PEM or DER
/// private key.
pub fn derive_ed25519_public_key(
    private_key_pem_or_der: &[u8],
) -> Result<([u8; 32], String, String), CryptoError> {
    let key_pair = load_ed25519_keypair(private_key_pem_or_der)?;
    let pub_slice = key_pair.public_key().as_ref();
    let public_key_bytes: [u8; 32] = pub_slice.try_into().map_err(|_| {
        CryptoError::InvalidKey(format!(
            "unexpected Ed25519 public key length: {} bytes",
            pub_slice.len()
        ))
    })?;
    let public_key_base64 = STANDARD.encode(public_key_bytes);
    let key_id = sha256_hex(&public_key_bytes)[..16].to_owned();
    Ok((public_key_bytes, public_key_base64, key_id))
}

/// Parses an Ed25519 PKCS#8 private key supplied as PEM text, base64-encoded PEM, or
/// base64-encoded PKCS#8 DER (common in CI secrets), returning validated PKCS#8 DER bytes.
pub fn decode_ed25519_private_key_text(raw: &str) -> Result<Vec<u8>, CryptoError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CryptoError::InvalidKey("Ed25519 private key input is empty".to_owned()));
    }
    let der = if trimmed.contains("-----BEGIN ") {
        decode_pem_block(trimmed, &["PRIVATE KEY"])?.1
    } else {
        let compact: String = trimmed.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let decoded = STANDARD.decode(&compact).map_err(|e| {
            CryptoError::InvalidKey(format!(
                "invalid Ed25519 private key (expected PKCS#8 PEM or base64 DER): {e}"
            ))
        })?;
        if let Ok(inner_text) = std::str::from_utf8(&decoded)
            && inner_text.contains("-----BEGIN ")
        {
            decode_pem_block(inner_text, &["PRIVATE KEY"])?.1
        } else {
            decoded
        }
    };
    let _ = load_ed25519_keypair(&der)?;
    Ok(der)
}

/// Parses an Ed25519 public key supplied either as raw base64 (32 bytes) or as a path to a `.pub`
/// file containing optional `#` comments and the base64 key, returning normalized base64.
pub fn parse_ed25519_public_key_input(raw_or_path: &str) -> Result<String, CryptoError> {
    let trimmed = raw_or_path.trim();
    if trimmed.is_empty() {
        return Err(CryptoError::InvalidKey("Ed25519 public key input is empty".to_owned()));
    }
    let content = if Path::new(trimmed).is_file() {
        std::fs::read_to_string(trimmed).map_err(|e| {
            CryptoError::Io(format!("failed to read public key file '{trimmed}': {e}"))
        })?
    } else {
        trimmed.to_owned()
    };
    let candidate = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .ok_or_else(|| CryptoError::InvalidKey("public key file contains no key data".to_owned()))?;
    if candidate.contains("PRIVATE KEY") {
        return Err(CryptoError::InvalidKey(
            "refusing private key where an Ed25519 public key was expected".to_owned(),
        ));
    }
    let decoded = STANDARD
        .decode(candidate)
        .map_err(|e| CryptoError::InvalidKey(format!("invalid base64 Ed25519 public key: {e}")))?;
    if decoded.len() != 32 {
        return Err(CryptoError::InvalidKey(format!(
            "Ed25519 public key must decode to 32 raw bytes (got {})",
            decoded.len()
        )));
    }
    Ok(candidate.to_owned())
}

/// Signs `message` with an Ed25519 PKCS#8 private key (PEM or DER), returning a 64-byte signature.
pub fn sign_ed25519(
    private_key_pem_or_der: &[u8],
    message: &[u8],
) -> Result<[u8; 64], CryptoError> {
    let key_pair = load_ed25519_keypair(private_key_pem_or_der)?;
    let sig = key_pair.sign(message);
    sig.as_ref().try_into().map_err(|_| {
        CryptoError::SigningFailed("unexpected Ed25519 signature length".to_owned())
    })
}

/// Signs `message` with an Ed25519 PKCS#8 private key and returns standard base64 of the 64-byte signature.
pub fn sign_ed25519_base64(
    private_key_pem_or_der: &[u8],
    message: &[u8],
) -> Result<String, CryptoError> {
    let sig = sign_ed25519(private_key_pem_or_der, message)?;
    Ok(STANDARD.encode(sig))
}

/// Verifies a 64-byte Ed25519 `signature` over `message` using a base64-encoded 32-byte raw public key.
pub fn verify_ed25519(
    public_key_base64: &str,
    message: &[u8],
    signature: &[u8],
) -> Result<(), CryptoError> {
    if signature.len() != 64 {
        return Err(CryptoError::InvalidSignature(format!(
            "Ed25519 signature must be 64 bytes (got {})",
            signature.len()
        )));
    }
    let pub_bytes = STANDARD
        .decode(public_key_base64.trim())
        .map_err(|e| CryptoError::InvalidKey(format!("invalid base64 Ed25519 public key: {e}")))?;
    if pub_bytes.len() != 32 {
        return Err(CryptoError::InvalidKey(format!(
            "Ed25519 public key must be 32 raw bytes (got {})",
            pub_bytes.len()
        )));
    }
    let peer_key = UnparsedPublicKey::new(&ED25519, &pub_bytes);
    peer_key
        .verify(message, signature)
        .map_err(|_| CryptoError::InvalidSignature("Ed25519 signature mismatch".to_owned()))
}

fn concat_domain_payload(domain: &[u8], payload: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if domain.is_empty() {
        return Err(CryptoError::InvalidInput("signing domain separator must not be empty".to_owned()));
    }
    let mut msg = Vec::with_capacity(domain.len() + payload.len());
    msg.extend_from_slice(domain);
    msg.extend_from_slice(payload);
    Ok(msg)
}

/// Signs `domain || payload` with an Ed25519 PKCS#8 private key (PEM or DER).
pub fn sign_domain_ed25519(
    private_key_pem_or_der: &[u8],
    domain: &[u8],
    payload: &[u8],
) -> Result<[u8; 64], CryptoError> {
    let msg = concat_domain_payload(domain, payload)?;
    sign_ed25519(private_key_pem_or_der, &msg)
}

/// Verifies a domain-separated Ed25519 signature over `domain || payload`.
pub fn verify_domain_ed25519(
    public_key_base64: &str,
    domain: &[u8],
    payload: &[u8],
    signature: &[u8],
) -> Result<(), CryptoError> {
    let msg = concat_domain_payload(domain, payload)?;
    verify_ed25519(public_key_base64, &msg, signature)
}

fn encode_jwt_signing_input(
    header: &serde_json::Value,
    claims: &serde_json::Value,
) -> Result<String, CryptoError> {
    let header_bytes = serde_json::to_vec(header)
        .map_err(|e| CryptoError::InvalidInput(format!("failed to serialize JWT header: {e}")))?;
    let claims_bytes = serde_json::to_vec(claims)
        .map_err(|e| CryptoError::InvalidInput(format!("failed to serialize JWT claims: {e}")))?;
    Ok(format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header_bytes),
        URL_SAFE_NO_PAD.encode(claims_bytes),
    ))
}

/// Mints an `ES256` (ECDSA P-256 + SHA-256, IEEE P1363 64-byte `r || s`) JWT from a PKCS#8 `.p8` PEM key.
pub fn mint_es256_jwt(
    pkcs8_pem: &str,
    header: &serde_json::Value,
    claims: &serde_json::Value,
) -> Result<String, CryptoError> {
    let (_, der) = decode_pem_block(pkcs8_pem, &["PRIVATE KEY"])?;
    let rng = SystemRandom::new();
    let key_pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &rng)
        .map_err(|_| {
            CryptoError::InvalidKey(
                "failed to parse P-256 PKCS#8 private key for ES256 JWT".to_owned(),
            )
        })?;
    let signing_input = encode_jwt_signing_input(header, claims)?;
    let sig = key_pair
        .sign(&rng, signing_input.as_bytes())
        .map_err(|_| CryptoError::SigningFailed("ES256 JWT signing failed".to_owned()))?;
    Ok(format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref())))
}

/// Mints an Apple App Store Connect REST API v1 `ES256` JWT from a `.p8` PEM private key.
pub fn mint_asc_es256_jwt(
    pkcs8_pem: &str,
    key_id: &str,
    issuer_id: &str,
    now_epoch_secs: u64,
    ttl_secs: u64,
) -> Result<String, CryptoError> {
    if key_id.trim().is_empty() || issuer_id.trim().is_empty() {
        return Err(CryptoError::InvalidInput(
            "App Store Connect key_id and issuer_id must not be empty".to_owned(),
        ));
    }
    let header = json!({
        "alg": "ES256",
        "kid": key_id,
        "typ": "JWT",
    });
    let claims = json!({
        "iss": issuer_id,
        "iat": now_epoch_secs,
        "exp": now_epoch_secs.saturating_add(ttl_secs),
        "aud": "appstoreconnect-v1",
    });
    mint_es256_jwt(pkcs8_pem, &header, &claims)
}

/// Mints an `RS256` (RSASSA-PKCS1-v1_5 + SHA-256) JWT from an RSA PKCS#8 (`PRIVATE KEY`) or
/// PKCS#1 (`RSA PRIVATE KEY`) PEM key (used for Google Play service account OAuth2 assertions).
pub fn mint_rs256_jwt(
    private_key_pem: &str,
    header: &serde_json::Value,
    claims: &serde_json::Value,
) -> Result<String, CryptoError> {
    let (label, der) = decode_pem_block(private_key_pem, &["PRIVATE KEY", "RSA PRIVATE KEY"])?;
    let key_pair = if label == "RSA PRIVATE KEY" {
        RsaKeyPair::from_der(&der)
    } else {
        RsaKeyPair::from_pkcs8(&der)
    }
    .map_err(|_| {
        CryptoError::InvalidKey(
            "failed to parse RSA private key for RS256 JWT (must be >= 2048-bit PKCS#8 or PKCS#1)"
                .to_owned(),
        )
    })?;

    let signing_input = encode_jwt_signing_input(header, claims)?;
    let rng = SystemRandom::new();
    let mut sig = vec![0u8; key_pair.public().modulus_len()];
    key_pair
        .sign(&RSA_PKCS1_SHA256, &rng, signing_input.as_bytes(), &mut sig)
        .map_err(|_| CryptoError::SigningFailed("RS256 JWT signing failed".to_owned()))?;
    Ok(format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(&sig)))
}

/// Mints a Google OAuth2 service-account `RS256` JWT assertion for Google Play API v3.
pub fn mint_google_service_account_jwt(
    private_key_pem: &str,
    client_email: &str,
    scope: &str,
    token_uri: &str,
    now_epoch_secs: u64,
    ttl_secs: u64,
) -> Result<String, CryptoError> {
    if client_email.trim().is_empty() || scope.trim().is_empty() || token_uri.trim().is_empty() {
        return Err(CryptoError::InvalidInput(
            "Google service account client_email, scope, and token_uri must not be empty"
                .to_owned(),
        ));
    }
    let header = json!({
        "alg": "RS256",
        "typ": "JWT",
    });
    let claims = json!({
        "iss": client_email,
        "scope": scope,
        "aud": token_uri,
        "iat": now_epoch_secs,
        "exp": now_epoch_secs.saturating_add(ttl_secs),
    });
    mint_rs256_jwt(private_key_pem, &header, &claims)
}

/// Returns the lowercase 64-character SHA-256 hex digest of an in-memory byte slice.
#[must_use]
pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

/// Streams `reader` through `ring::digest::SHA256` in 64 KiB chunks, returning `(hex_digest, byte_len)`.
pub fn sha256_reader_hex<R: Read>(reader: &mut R) -> Result<(String, u64), CryptoError> {
    let mut ctx = Context::new(&SHA256);
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| CryptoError::Io(format!("failed reading stream for SHA-256: {e}")))?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    let digest = ctx.finish();
    Ok((hex_lower(digest.as_ref()), total))
}

/// Streams a file on disk through `ring::digest::SHA256`, returning `(hex_digest, file_size_bytes)`.
pub fn sha256_file_hex(path: &Path) -> Result<(String, u64), CryptoError> {
    let file = File::open(path).map_err(|e| {
        CryptoError::Io(format!("failed to open '{}' for SHA-256: {e}", path.display()))
    })?;
    let mut reader = BufReader::new(file);
    sha256_reader_hex(&mut reader)
}

#[cfg(test)]
#[path = "crypto_tests.rs"]
mod tests;
