//! Streaming bounded brotli/gzip decompression, SHA-256 verification, Ed25519 signature
//! verification (`ring`), and content-addressed `.wasm` + `ETag` cache.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use base64::Engine as _;
use brotli_decompressor::Decompressor;
use flate2::read::GzDecoder;
use nativeview_codec::{NvCodec, NvDecode, NvEncode};
use ring::signature::{UnparsedPublicKey, ED25519};
use sha2::{Digest, Sha256};

use crate::policy::OriginId;

use super::freshness::ManifestFreshness;
use super::{ManifestError, MAX_MANIFEST_BYTES, MAX_WASM_DECOMPRESSED_BYTES};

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
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct CachedManifestEntry {
    /// Raw manifest JSON bytes.
    pub body: Vec<u8>,
    /// Optional HTTP `ETag` header value for conditional `If-None-Match` revalidation.
    pub etag: Option<String>,
    pub(super) freshness: Option<ManifestFreshness>,
}

/// Summary returned by [`WasmCache::evict_origin`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OriginCacheEviction {
    /// Number of `.wasm` entries deleted (only when no other origin still references the digest).
    pub wasm_entries_removed: usize,
    /// Number of cached manifest entries deleted for the origin.
    pub manifest_entries_removed: usize,
}

#[derive(Debug, Clone, Default)]
struct OriginCacheIndex {
    wasm_sha256s: BTreeSet<String>,
    manifest_keys: BTreeSet<String>,
}

impl OriginCacheIndex {
    fn encode(&self) -> Vec<u8> {
        let mut out = String::new();
        for sha in &self.wasm_sha256s {
            out.push_str("w ");
            out.push_str(sha);
            out.push('\n');
        }
        for key in &self.manifest_keys {
            out.push_str("m ");
            out.push_str(key);
            out.push('\n');
        }
        out.into_bytes()
    }

    fn decode(bytes: &[u8]) -> Self {
        let mut idx = Self::default();
        let Ok(text) = core::str::from_utf8(bytes) else {
            return idx;
        };
        for line in text.lines() {
            if let Some(sha) = line.strip_prefix("w ")
                && is_valid_sha256_hex(sha)
            {
                idx.wasm_sha256s.insert(sha.to_owned());
            } else if let Some(key) = line.strip_prefix("m ")
                && is_valid_sha256_hex(key)
            {
                idx.manifest_keys.insert(key.to_owned());
            }
        }
        idx
    }
}

enum CacheBackend {
    Memory {
        wasm: Mutex<HashMap<String, Vec<u8>>>,
        manifests: Mutex<HashMap<String, CachedManifestEntry>>,
        origins: Mutex<HashMap<String, OriginCacheIndex>>,
    },
    Disk {
        root: PathBuf,
        index_lock: Mutex<()>,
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
                origins: Mutex::new(HashMap::new()),
            },
        }
    }

    /// Creates a disk-backed content-addressed cache rooted at `root`.
    #[must_use]
    pub fn on_disk(root: impl Into<PathBuf>) -> Self {
        Self {
            backend: CacheBackend::Disk {
                root: root.into(),
                index_lock: Mutex::new(()),
            },
        }
    }

    /// Returns the content-addressed disk path `<root>/wasm/<sha256>.wasm`, if disk-backed.
    #[must_use]
    pub fn wasm_path(&self, sha256: &str) -> Option<PathBuf> {
        if !is_valid_sha256_hex(sha256) {
            return None;
        }
        match &self.backend {
            CacheBackend::Disk { root, .. } => Some(root.join("wasm").join(format!("{sha256}.wasm"))),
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
            CacheBackend::Disk { root, .. } => {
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
            CacheBackend::Disk { root, .. } => {
                let dir = root.join("wasm");
                fs::create_dir_all(&dir)
                    .map_err(|e| ManifestError::CacheIo(e.to_string()))?;
                let final_path = dir.join(format!("{sha256}.wasm"));
                atomic_write_file(&final_path, bytes)
            }
        }
    }

    /// Records that `origin` owns or references cached `.wasm` digest `sha256`.
    pub fn record_wasm_for_origin(
        &self,
        origin: &OriginId,
        sha256: &str,
    ) -> Result<(), ManifestError> {
        if !is_valid_sha256_hex(sha256) {
            return Err(ManifestError::InvalidManifest("invalid sha256 cache key".into()));
        }
        self.update_origin_index(origin, |idx| {
            idx.wasm_sha256s.insert(sha256.to_owned())
        })
    }

    /// Stores verified `.wasm` bytes under `sha256` and associates the entry with `origin`.
    pub fn put_wasm_for_origin(
        &self,
        origin: &OriginId,
        sha256: &str,
        bytes: &[u8],
    ) -> Result<(), ManifestError> {
        self.put_wasm(sha256, bytes)?;
        self.record_wasm_for_origin(origin, sha256)
    }

    /// Retrieves a cached manifest body + `ETag` for `manifest_url`, if present.
    #[must_use]
    pub fn get_manifest(&self, manifest_url: &str) -> Option<CachedManifestEntry> {
        let key = sha256_hex(manifest_url.as_bytes());
        match &self.backend {
            CacheBackend::Memory { manifests, .. } => {
                manifests.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned()
            }
            CacheBackend::Disk { root, .. } => {
                let file = fs::File::open(root.join("manifests").join(format!("{key}.nv"))).ok()?;
                let mut bytes = Vec::new();
                // Bound cache reads before decoding data from disk. Metadata is small compared
                // with the existing network limit for a manifest and its HTTP headers.
                file.take((MAX_MANIFEST_BYTES + 64 * 1024 + 1) as u64)
                    .read_to_end(&mut bytes)
                    .ok()?;
                if bytes.len() > MAX_MANIFEST_BYTES + 64 * 1024 {
                    return None;
                }
                CachedManifestEntry::decode_exact(&bytes).ok()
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
        self.write_manifest(manifest_url, CachedManifestEntry {
            body: body.to_vec(),
            etag: etag.map(ToOwned::to_owned),
            freshness: None,
        })
    }

    fn write_manifest(
        &self,
        manifest_url: &str,
        entry: CachedManifestEntry,
    ) -> Result<(), ManifestError> {
        let key = sha256_hex(manifest_url.as_bytes());
        match &self.backend {
            CacheBackend::Memory { manifests, .. } => {
                manifests.lock().unwrap_or_else(|e| e.into_inner()).insert(key, entry);
                Ok(())
            }
            CacheBackend::Disk { root, .. } => {
                let dir = root.join("manifests");
                fs::create_dir_all(&dir)
                    .map_err(|e| ManifestError::CacheIo(e.to_string()))?;
                let bytes = entry.encode_to_vec().map_err(|e| ManifestError::CacheIo(e.to_string()))?;
                atomic_write_file(&dir.join(format!("{key}.nv")), &bytes)?;
                let _ = fs::remove_file(dir.join(format!("{key}.json")));
                let _ = fs::remove_file(dir.join(format!("{key}.etag")));
                Ok(())
            }
        }
    }

    /// Stores a manifest JSON body + optional `ETag` and associates it with `origin`.
    pub fn put_manifest_for_origin(
        &self,
        origin: &OriginId,
        manifest_url: &str,
        body: &[u8],
        etag: Option<&str>,
    ) -> Result<(), ManifestError> {
        self.put_manifest_entry_for_origin(origin, manifest_url, CachedManifestEntry {
            body: body.to_vec(), etag: etag.map(ToOwned::to_owned), freshness: None,
        })
    }

    pub(super) fn put_manifest_entry_for_origin(
        &self,
        origin: &OriginId,
        manifest_url: &str,
        entry: CachedManifestEntry,
    ) -> Result<(), ManifestError> {
        self.write_manifest(manifest_url, entry)?;
        let key = sha256_hex(manifest_url.as_bytes());
        self.update_origin_index(origin, |idx| idx.manifest_keys.insert(key))
    }

    pub(super) fn remove_manifest(&self, manifest_url: &str) {
        let key = sha256_hex(manifest_url.as_bytes());
        match &self.backend {
            CacheBackend::Memory { manifests, .. } => {
                manifests.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
            }
            CacheBackend::Disk { root, .. } => {
                let _ = fs::remove_file(root.join("manifests").join(format!("{key}.nv")));
            }
        }
    }

    /// Evicts cached manifest entries and unshared `.wasm` binaries tracked for `origin`.
    pub fn evict_origin(&self, origin: &OriginId) -> OriginCacheEviction {
        let mut evicted = OriginCacheEviction::default();
        let origin_hex = origin.as_hex();
        match &self.backend {
            CacheBackend::Memory {
                wasm,
                manifests,
                origins,
            } => {
                let mut origins_guard = origins.lock().unwrap_or_else(|e| e.into_inner());
                let Some(removed_idx) = origins_guard.remove(origin_hex) else {
                    return evicted;
                };
                let mut still_referenced = BTreeSet::new();
                for other in origins_guard.values() {
                    still_referenced.extend(other.wasm_sha256s.iter().cloned());
                }
                drop(origins_guard);

                let mut m_guard = manifests.lock().unwrap_or_else(|e| e.into_inner());
                for key in &removed_idx.manifest_keys {
                    if m_guard.remove(key).is_some() {
                        evicted.manifest_entries_removed += 1;
                    }
                }
                drop(m_guard);

                let mut w_guard = wasm.lock().unwrap_or_else(|e| e.into_inner());
                for sha in &removed_idx.wasm_sha256s {
                    if !still_referenced.contains(sha) && w_guard.remove(sha).is_some() {
                        evicted.wasm_entries_removed += 1;
                    }
                }
            }
            CacheBackend::Disk { root, index_lock } => {
                let _guard = index_lock.lock().unwrap_or_else(|e| e.into_inner());
                let origins_dir = root.join("origins");
                let idx_path = origins_dir.join(format!("{origin_hex}.idx"));
                let Ok(raw_idx) = fs::read(&idx_path) else {
                    return evicted;
                };
                let removed_idx = OriginCacheIndex::decode(&raw_idx);
                let _ = fs::remove_file(&idx_path);

                let mut still_referenced = BTreeSet::new();
                if let Ok(entries) = fs::read_dir(&origins_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.extension().and_then(|e| e.to_str()) == Some("idx")
                            && let Ok(bytes) = fs::read(&p)
                        {
                            let other = OriginCacheIndex::decode(&bytes);
                            still_referenced.extend(other.wasm_sha256s);
                        }
                    }
                }

                let manifests_dir = root.join("manifests");
                for key in &removed_idx.manifest_keys {
                    let entry = manifests_dir.join(format!("{key}.nv"));
                    if fs::remove_file(&entry).is_ok() {
                        evicted.manifest_entries_removed += 1;
                    }
                    let _ = fs::remove_file(manifests_dir.join(format!("{key}.etag")));
                    let _ = fs::remove_file(manifests_dir.join(format!("{key}.json")));
                }

                let wasm_dir = root.join("wasm");
                let cwasm_dir = root.join("cwasm");
                for sha in &removed_idx.wasm_sha256s {
                    if !still_referenced.contains(sha) {
                        if fs::remove_file(wasm_dir.join(format!("{sha}.wasm"))).is_ok() {
                            evicted.wasm_entries_removed += 1;
                        }
                        if let Ok(cwasm_entries) = fs::read_dir(&cwasm_dir) {
                            let prefix = format!("{sha}-");
                            for entry in cwasm_entries.flatten() {
                                let p = entry.path();
                                if let Some(name) = p.file_name().and_then(|n| n.to_str())
                                    && name.starts_with(&prefix)
                                    && name.ends_with(".cwasm")
                                {
                                    let _ = fs::remove_file(p);
                                }
                            }
                        }
                    }
                }
            }
        }
        evicted
    }

    fn update_origin_index(
        &self,
        origin: &OriginId,
        mutate: impl FnOnce(&mut OriginCacheIndex) -> bool,
    ) -> Result<(), ManifestError> {
        let origin_hex = origin.as_hex();
        match &self.backend {
            CacheBackend::Memory { origins, .. } => {
                let mut guard = origins.lock().unwrap_or_else(|e| e.into_inner());
                let entry = guard.entry(origin_hex.to_owned()).or_default();
                let _ = mutate(entry);
                Ok(())
            }
            CacheBackend::Disk { root, index_lock } => {
                let _guard = index_lock.lock().unwrap_or_else(|e| e.into_inner());
                let dir = root.join("origins");
                let path = dir.join(format!("{origin_hex}.idx"));
                let mut idx = fs::read(&path)
                    .map(|b| OriginCacheIndex::decode(&b))
                    .unwrap_or_default();
                if mutate(&mut idx) {
                    fs::create_dir_all(&dir)
                        .map_err(|e| ManifestError::CacheIo(e.to_string()))?;
                    atomic_write_file(&path, &idx.encode())?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn verify_eviction(cache: &WasmCache) {
        let origin_a = OriginId::from_canonical_origin("https://a.example");
        let origin_b = OriginId::from_canonical_origin("https://b.example");
        let wasm_a = b"wasm-only-a";
        let wasm_shared = b"wasm-shared-ab";
        let sha_a = sha256_hex(wasm_a);
        let sha_shared = sha256_hex(wasm_shared);

        cache
            .put_wasm_for_origin(&origin_a, &sha_a, wasm_a)
            .expect("put a");
        cache
            .put_wasm_for_origin(&origin_a, &sha_shared, wasm_shared)
            .expect("put shared a");
        cache
            .record_wasm_for_origin(&origin_b, &sha_shared)
            .expect("record shared b");
        cache
            .put_manifest_for_origin(
                &origin_a,
                "https://a.example/.well-known/nativeview.json",
                br#"{"schema_version":1}"#,
                Some("\"v1\""),
            )
            .expect("put manifest a");
        cache
            .put_manifest_for_origin(
                &origin_b,
                "https://b.example/.well-known/nativeview.json",
                br#"{"schema_version":1}"#,
                None,
            )
            .expect("put manifest b");

        let ev_a = cache.evict_origin(&origin_a);
        assert_eq!(ev_a.wasm_entries_removed, 1);
        assert_eq!(ev_a.manifest_entries_removed, 1);
        assert!(cache.get_wasm(&sha_a).is_none());
        assert!(cache
            .get_manifest("https://a.example/.well-known/nativeview.json")
            .is_none());
        // Shared wasm and origin B's manifest must stay intact until B is evicted.
        assert_eq!(cache.get_wasm(&sha_shared).as_deref(), Some(wasm_shared.as_slice()));
        assert!(cache
            .get_manifest("https://b.example/.well-known/nativeview.json")
            .is_some());

        let ev_b = cache.evict_origin(&origin_b);
        assert_eq!(ev_b.wasm_entries_removed, 1);
        assert_eq!(ev_b.manifest_entries_removed, 1);
        assert!(cache.get_wasm(&sha_shared).is_none());
        assert!(cache
            .get_manifest("https://b.example/.well-known/nativeview.json")
            .is_none());
    }

    #[test]
    fn evict_origin_in_memory_and_on_disk() {
        verify_eviction(&WasmCache::in_memory());
        let dir = tempfile::tempdir().expect("tempdir");
        verify_eviction(&WasmCache::on_disk(dir.path()));
    }
}
