//! Streaming bounded brotli/gzip decompression, SHA-256 verification, Ed25519 signature
//! verification (`ring`), and content-addressed `.wasm` + `ETag` cache.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use base64::Engine as _;
use brotli_decompressor::Decompressor;
use flate2::read::GzDecoder;
use ring::signature::{UnparsedPublicKey, ED25519};
use sha2::{Digest, Sha256};

use super::{ManifestError, MAX_WASM_DECOMPRESSED_BYTES};

/// Computes the lowercase 64-character hex SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        let hi = HEX_LOWER[(b >> 4) as usize];
        let lo = HEX_LOWER[(b & 0x0F) as usize];
        out.push(hi as char);
        out.push(lo as char);
    }
    out
}

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

/// Builds the domain-separated, length-prefixed canonical message signed by Ed25519 for a
/// manifest route entry: `(app_id, origin, route_prefix, sha256)`.
#[must_use]
pub fn canonical_signature_message(
    app_id: &str,
    origin: &str,
    route_prefix: &str,
    sha256: &str,
) -> Vec<u8> {
    let domain = b"nativeview-guest-wasm-v1\0";
    let cap = domain.len()
        + 16
        + app_id.len()
        + origin.len()
        + route_prefix.len()
        + sha256.len();
    let mut buf = Vec::with_capacity(cap);
    buf.extend_from_slice(domain);
    for field in [app_id, origin, route_prefix, sha256] {
        buf.extend_from_slice(&(field.len() as u32).to_le_bytes());
        buf.extend_from_slice(field.as_bytes());
    }
    buf
}

/// Verifies a standard base64-encoded Ed25519 signature over canonical
/// `(app_id, origin, route_prefix, sha256)` using `ring::signature::ED25519`.
pub fn verify_ed25519_signature(
    public_key: &[u8],
    sig_b64: &str,
    app_id: &str,
    origin: &str,
    route_prefix: &str,
    sha256: &str,
) -> Result<(), ManifestError> {
    if public_key.len() != 32 {
        return Err(ManifestError::SignatureInvalid(
            "Ed25519 public key must be 32 bytes".into(),
        ));
    }
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(sig_b64.trim())
        .map_err(|_| ManifestError::SignatureInvalid("malformed base64 signature".into()))?;
    if sig_bytes.len() != 64 {
        return Err(ManifestError::SignatureInvalid(
            "Ed25519 signature must be 64 bytes".into(),
        ));
    }
    let msg = canonical_signature_message(app_id, origin, route_prefix, sha256);
    let verifier = UnparsedPublicKey::new(&ED25519, public_key);
    verifier
        .verify(&msg, &sig_bytes)
        .map_err(|_| ManifestError::SignatureInvalid("Ed25519 signature verification failed".into()))
}

/// Streaming decompression for `identity`, `br`, or `gzip` enforcing a hard `max_bytes` ceiling
/// before allocating the full output (defends against decompression bombs).
pub fn decompress_bounded(
    raw: &[u8],
    content_encoding: Option<&str>,
    max_bytes: usize,
) -> Result<Vec<u8>, ManifestError> {
    let limit = max_bytes.min(MAX_WASM_DECOMPRESSED_BYTES);
    let enc = content_encoding.map(str::trim).unwrap_or("");
    if enc.is_empty() || enc.eq_ignore_ascii_case("identity") {
        if raw.len() > limit {
            return Err(ManifestError::WasmTooLarge {
                actual: raw.len(),
                limit,
            });
        }
        Ok(raw.to_vec())
    } else if enc.eq_ignore_ascii_case("br") {
        let mut dec = Decompressor::new(raw, 4096);
        read_bounded(&mut dec, limit)
    } else if enc.eq_ignore_ascii_case("gzip") || enc.eq_ignore_ascii_case("x-gzip") {
        let mut dec = GzDecoder::new(raw);
        read_bounded(&mut dec, limit)
    } else {
        Err(ManifestError::DecompressionFailed(format!(
            "unsupported Content-Encoding `{enc}`"
        )))
    }
}

fn read_bounded<R: Read>(reader: &mut R, limit: usize) -> Result<Vec<u8>, ManifestError> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let n = reader
            .read(&mut chunk)
            .map_err(|e| ManifestError::DecompressionFailed(e.to_string()))?;
        if n == 0 {
            break;
        }
        let next_len = out.len().saturating_add(n);
        if next_len > limit {
            return Err(ManifestError::WasmTooLarge {
                actual: next_len,
                limit,
            });
        }
        out.extend_from_slice(&chunk[..n]);
    }
    Ok(out)
}

/// Cached manifest metadata stored alongside an origin's `ETag`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedManifestEntry {
    /// Raw manifest JSON bytes.
    pub body: Vec<u8>,
    /// Optional HTTP `ETag` header value for conditional `If-None-Match` revalidation.
    pub etag: Option<String>,
}

enum CacheBackend {
    Memory {
        wasm: Mutex<HashMap<String, Vec<u8>>>,
        manifests: Mutex<HashMap<String, CachedManifestEntry>>,
    },
    Disk {
        root: PathBuf,
    },
}

/// Content-addressed `.wasm` (`<root>/wasm/<sha256>.wasm`) and manifest `ETag` cache.
pub struct WasmCache {
    backend: CacheBackend,
}

impl WasmCache {
    /// Creates an in-memory cache (for tests or ephemeral sessions).
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            backend: CacheBackend::Memory {
                wasm: Mutex::new(HashMap::new()),
                manifests: Mutex::new(HashMap::new()),
            },
        }
    }

    /// Creates a disk-backed content-addressed cache rooted at `root`.
    #[must_use]
    pub fn on_disk(root: impl Into<PathBuf>) -> Self {
        Self {
            backend: CacheBackend::Disk { root: root.into() },
        }
    }

    /// Returns the content-addressed disk path `<root>/wasm/<sha256>.wasm`, if disk-backed.
    #[must_use]
    pub fn wasm_path(&self, sha256: &str) -> Option<PathBuf> {
        if !is_valid_sha256_hex(sha256) {
            return None;
        }
        match &self.backend {
            CacheBackend::Disk { root } => Some(root.join("wasm").join(format!("{sha256}.wasm"))),
            CacheBackend::Memory { .. } => None,
        }
    }

    /// Reads and verifies cached `.wasm` bytes by exact `sha256` hex digest.
    ///
    /// Corrupt or tampered cache files fail SHA-256 re-verification and return `None`.
    pub fn get_wasm(&self, sha256: &str) -> Option<Vec<u8>> {
        if !is_valid_sha256_hex(sha256) {
            return None;
        }
        let bytes = match &self.backend {
            CacheBackend::Memory { wasm, .. } => {
                wasm.lock().unwrap_or_else(|e| e.into_inner()).get(sha256).cloned()?
            }
            CacheBackend::Disk { root } => {
                let path = root.join("wasm").join(format!("{sha256}.wasm"));
                fs::read(path).ok()?
            }
        };
        if bytes.len() <= MAX_WASM_DECOMPRESSED_BYTES && sha256_hex(&bytes) == sha256 {
            Some(bytes)
        } else {
            None
        }
    }

    /// Stores verified `.wasm` bytes content-addressed under `sha256`.
    pub fn put_wasm(&self, sha256: &str, bytes: &[u8]) -> Result<(), ManifestError> {
        if !is_valid_sha256_hex(sha256) {
            return Err(ManifestError::InvalidManifest("invalid sha256 cache key".into()));
        }
        match &self.backend {
            CacheBackend::Memory { wasm, .. } => {
                wasm.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(sha256.to_owned(), bytes.to_vec());
                Ok(())
            }
            CacheBackend::Disk { root } => {
                let dir = root.join("wasm");
                fs::create_dir_all(&dir)
                    .map_err(|e| ManifestError::CacheIo(e.to_string()))?;
                let final_path = dir.join(format!("{sha256}.wasm"));
                atomic_write_file(&final_path, bytes)
            }
        }
    }

    /// Retrieves a cached manifest body + `ETag` for `manifest_url`, if present.
    #[must_use]
    pub fn get_manifest(&self, manifest_url: &str) -> Option<CachedManifestEntry> {
        let key = sha256_hex(manifest_url.as_bytes());
        match &self.backend {
            CacheBackend::Memory { manifests, .. } => {
                manifests.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned()
            }
            CacheBackend::Disk { root } => {
                let dir = root.join("manifests");
                let body = fs::read(dir.join(format!("{key}.json"))).ok()?;
                let etag = fs::read_to_string(dir.join(format!("{key}.etag")))
                    .ok()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty());
                Some(CachedManifestEntry { body, etag })
            }
        }
    }

    /// Stores a manifest JSON body and optional `ETag` for `manifest_url`.
    pub fn put_manifest(
        &self,
        manifest_url: &str,
        body: &[u8],
        etag: Option<&str>,
    ) -> Result<(), ManifestError> {
        let key = sha256_hex(manifest_url.as_bytes());
        match &self.backend {
            CacheBackend::Memory { manifests, .. } => {
                manifests.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    key,
                    CachedManifestEntry {
                        body: body.to_vec(),
                        etag: etag.map(ToOwned::to_owned),
                    },
                );
                Ok(())
            }
            CacheBackend::Disk { root } => {
                let dir = root.join("manifests");
                fs::create_dir_all(&dir)
                    .map_err(|e| ManifestError::CacheIo(e.to_string()))?;
                atomic_write_file(&dir.join(format!("{key}.json")), body)?;
                let etag_path = dir.join(format!("{key}.etag"));
                if let Some(tag) = etag {
                    atomic_write_file(&etag_path, tag.as_bytes())?;
                } else {
                    let _ = fs::remove_file(&etag_path);
                }
                Ok(())
            }
        }
    }
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

static TMP_FILE_NONCE: AtomicU64 = AtomicU64::new(0);

fn atomic_write_file(path: &Path, bytes: &[u8]) -> Result<(), ManifestError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let seq = TMP_FILE_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{}.{pid}.{seq}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("nv")
    ));
    fs::write(&tmp, bytes).map_err(|e| ManifestError::CacheIo(e.to_string()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        ManifestError::CacheIo(e.to_string())
    })
}
