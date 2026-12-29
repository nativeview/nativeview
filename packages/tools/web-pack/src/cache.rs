//! Step-level `xxh64` build cache for expensive `nativeview-web-pack` transforms (`wasm-opt`,
//! Brotli quality-11, Gzip level-9, and RFC 9842 `.dcb` compression dictionary deltas).
//!
//! Keys are computed deterministically using `nativeview_hash::xxh64` over `(step, input bytes,
//! tool/pass fingerprint)`, so editing HTML/CSS/MDX/images skips `wasm-opt` and q11 Brotli.

use std::fs;
use std::hash::Hash;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_hash::{Xxh64Hasher, xxh64};
use serde::{Deserialize, Serialize};

use crate::wasm_opt::{WASM_OPT_FEATURE_FLAGS, WASM_OPT_PASSES, WasmDebugInfo, WasmOptOptions};

const CACHE_SEED_LO: u64 = 0x4E56_5743_4143_4845; // "NVWCACHE"
const CACHE_SEED_HI: u64 = 0x5750_5354_4550_4B32; // "WPSTEPK2"

static CACHE_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Cache hit/miss counters collected during a [`crate::pack_web_bundle`] run.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CacheStats {
    /// Previously validated split modules reused (Primary, shared and route).
    pub split_hits: usize,
    /// Split modules encoded and validated on this build.
    pub split_misses: usize,
    pub wasm_opt_hits: usize,
    pub wasm_opt_misses: usize,
    pub brotli_hits: usize,
    pub brotli_misses: usize,
    pub gzip_hits: usize,
    pub gzip_misses: usize,
    pub dcb_hits: usize,
    pub dcb_misses: usize,
    pub image_hits: usize,
    pub image_misses: usize,
}

impl CacheStats {
    /// Total step cache hits across all stages.
    #[must_use]
    pub const fn total_hits(&self) -> usize {
        self.split_hits + self.wasm_opt_hits + self.brotli_hits + self.gzip_hits + self.dcb_hits + self.image_hits
    }

    /// Total step cache misses across all stages.
    #[must_use]
    pub const fn total_misses(&self) -> usize {
        self.split_misses
            + self.wasm_opt_misses
            + self.brotli_misses
            + self.gzip_misses
            + self.dcb_misses
            + self.image_misses
    }
}

/// Cached metadata paired with an optimized `.wasm` binary inside [`BuildCache`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CachedWasmOptMeta {
    pub sorted_funcs: Option<usize>,
    pub wasm_opt_applied: bool,
    #[serde(default)]
    pub has_source_map: bool,
}

// Bind the entire optimized result, including any map, to its input key. This is the
// last transformation between a validated split module and the public asset.
fn optimized_checksum(key: &str, wasm: &[u8], map: Option<&[u8]>, meta: &CachedWasmOptMeta) -> u64 {
    let mut hash = Xxh64Hasher::new(CACHE_SEED_HI);
    (key, wasm, map, meta).hash(&mut hash);
    hash.digest()
}

/// Computes a deterministic 32-hex `xxh64`-derived step cache key over
/// `(step, input bytes, fingerprint)`.
#[must_use]
pub fn step_cache_key(step: &str, input: &[u8], fingerprint: &str) -> String {
    let mut buf = Vec::with_capacity(step.len() + fingerprint.len() + input.len() + 24);
    buf.extend_from_slice(&(step.len() as u64).to_le_bytes());
    buf.extend_from_slice(step.as_bytes());
    buf.extend_from_slice(&(fingerprint.len() as u64).to_le_bytes());
    buf.extend_from_slice(fingerprint.as_bytes());
    buf.extend_from_slice(&(input.len() as u64).to_le_bytes());
    buf.extend_from_slice(input);

    let lo = xxh64(&buf, CACHE_SEED_LO);
    let hi = xxh64(&buf, CACHE_SEED_HI);
    format!("{lo:016x}{hi:016x}")
}

/// Builds a tool + pass fingerprint string for [`WasmOptOptions`] so upgrading `wasm-opt`
/// or editing passes automatically invalidates cached `.wasm` outputs.
#[must_use]
pub fn wasm_opt_fingerprint(opts: &WasmOptOptions) -> String {
    let opt_ver = if opts.run_wasm_opt {
        let bin = opts
            .wasm_opt_bin
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| std::env::var("WASM_OPT").ok().filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| "wasm-opt".to_owned());
        probe_tool_version(&bin)
    } else {
        "disabled".to_owned()
    };

    let debug_tag = match &opts.debug_info {
        WasmDebugInfo::Strip => "strip".to_owned(),
        WasmDebugInfo::Dwarf => "dwarf".to_owned(),
        WasmDebugInfo::SourceMap {
            source_map_url: None,
        } => "sourcemap:none".to_owned(),
        WasmDebugInfo::SourceMap {
            source_map_url: Some(url),
        } => format!("sourcemap:some:{url}"),
    };

    format!(
        "v4|sort={}|opt={}:{opt_ver}|debug={debug_tag}|features={}|passes={}|extra={}",
        opts.sort_funcs,
        opts.run_wasm_opt,
        WASM_OPT_FEATURE_FLAGS.join(","),
        WASM_OPT_PASSES.join(","),
        opts.extra_passes.join(","),
    )
}

fn probe_tool_version(bin: &str) -> String {
    match Command::new(bin).arg("--version").output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let first = stdout.lines().next().unwrap_or("").trim();
            if first.is_empty() {
                format!("present:{bin}")
            } else {
                first.to_owned()
            }
        }
        Ok(_) => format!("present:{bin}"),
        Err(_) => format!("missing:{bin}"),
    }
}

/// Directory-backed content-addressed cache for `nativeview-web-pack` pipeline steps.
#[derive(Debug, Clone)]
pub struct BuildCache {
    root: PathBuf,
}

impl BuildCache {
    /// Opens or creates a step cache rooted at `root` (e.g. `target/nv-web-cache`).
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Root cache directory on disk.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Reads cached raw bytes for `(namespace, key)`, returning `None` on miss.
    pub fn get(&self, namespace: &str, key: &str) -> Option<Vec<u8>> {
        let path = self.entry_path(namespace, key);
        read_regular(&path)
    }

    /// Atomically stores raw `bytes` under `(namespace, key)`.
    pub fn put(&self, namespace: &str, key: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.entry_path(namespace, key);
        write_atomic(&path, bytes)
    }

    /// Reads a cached optimized `.wasm` binary and its [`CachedWasmOptMeta`].
    pub fn get_wasm_opt(&self, key: &str) -> Option<(Vec<u8>, CachedWasmOptMeta)> {
        self.get_wasm_opt_with_map(key).map(|(bytes, _, meta)| (bytes, meta))
    }

    /// Atomically stores an optimized `.wasm` binary and its [`CachedWasmOptMeta`].
    pub fn put_wasm_opt(
        &self,
        key: &str,
        wasm_bytes: &[u8],
        meta: &CachedWasmOptMeta,
    ) -> io::Result<()> {
        self.put_wasm_opt_with_map(key, wasm_bytes, None, meta)
    }

    /// Reads a cached optimized `.wasm` binary, optional `.wasm.map` bytes, and its [`CachedWasmOptMeta`].
    pub fn get_wasm_opt_with_map(
        &self,
        key: &str,
    ) -> Option<(Vec<u8>, Option<Vec<u8>>, CachedWasmOptMeta)> {
        let meta_bytes = self.get("wasm-opt", &format!("{key}.meta.json"))?;
        let (meta, checksum): (CachedWasmOptMeta, u64) = serde_json::from_slice(&meta_bytes).ok()?;
        let wasm = self.get("wasm-opt", &format!("{key}.wasm"))?;
        let map = if meta.has_source_map {
            Some(self.get("wasm-opt", &format!("{key}.wasm.map"))?)
        } else {
            None
        };
        (optimized_checksum(key, &wasm, map.as_deref(), &meta) == checksum)
            .then_some((wasm, map, meta))
    }

    /// Atomically stores an optimized `.wasm` binary, optional `.wasm.map`, and [`CachedWasmOptMeta`].
    pub fn put_wasm_opt_with_map(
        &self,
        key: &str,
        wasm_bytes: &[u8],
        source_map_bytes: Option<&[u8]>,
        meta: &CachedWasmOptMeta,
    ) -> io::Result<()> {
        if meta.has_source_map != source_map_bytes.is_some() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "inconsistent WASM source map"));
        }
        let checksum = optimized_checksum(key, wasm_bytes, source_map_bytes, meta);
        let meta_bytes = serde_json::to_vec(&(meta, checksum))?;
        if let Some(map) = source_map_bytes {
            self.put("wasm-opt", &format!("{key}.wasm.map"), map)?;
        }
        self.put("wasm-opt", &format!("{key}.wasm"), wasm_bytes)?;
        self.put("wasm-opt", &format!("{key}.meta.json"), &meta_bytes)
    }

    fn entry_path(&self, namespace: &str, key: &str) -> PathBuf {
        self.root.join(namespace).join(key)
    }
}

pub(crate) fn write_atomic(dst: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = dst.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let (tmp, mut file) = loop {
        let seq = CACHE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dst.with_file_name(format!(
            ".{}.tmp-{}-{seq}",
            dst.file_name().and_then(|n| n.to_str()).unwrap_or("cache"),
            std::process::id(),
        ));
        match fs::File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    };
    let written = file.write_all(bytes);
    drop(file);
    if let Err(err) = written {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    crate::fs_util::atomic_replace_file_io(&tmp, dst)
}

/// A cache entry or output symlink is never a hit. Replacement targets the link itself.
pub(crate) fn read_regular(path: &Path) -> Option<Vec<u8>> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    fs::read(path).ok()
}

pub(crate) fn write_if_changed(dst: &Path, bytes: &[u8]) -> io::Result<()> {
    if read_regular(dst).as_deref() == Some(bytes) {
        return Ok(());
    }
    write_atomic(dst, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_is_deterministic_and_sensitive_to_input_and_fingerprint() {
        let k1 = step_cache_key("brotli", b"hello wasm", "q11-w22");
        let k2 = step_cache_key("brotli", b"hello wasm", "q11-w22");
        let k3 = step_cache_key("brotli", b"hello wasm!", "q11-w22");
        let k4 = step_cache_key("brotli", b"hello wasm", "q9-w22");
        let k5 = step_cache_key("gzip", b"hello wasm", "q11-w22");
        assert_eq!(k1, k2);
        assert_eq!(k1.len(), 32);
        assert_ne!(k1, k3);
        assert_ne!(k1, k4);
        assert_ne!(k1, k5);
    }

    #[test]
    fn build_cache_roundtrips_bytes_and_wasm_opt_meta() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cache = BuildCache::new(tmp.path().join("nv-web-cache"));
        assert!(cache.get("br", "missing").is_none());
        cache.put("br", "abc", b"compressed").expect("put");
        assert_eq!(cache.get("br", "abc").as_deref(), Some(&b"compressed"[..]));

        let meta = CachedWasmOptMeta {
            sorted_funcs: Some(42),
            wasm_opt_applied: true,
            has_source_map: false,
        };
        cache
            .put_wasm_opt("k1", b"\0asm\x01\0\0\0", &meta)
            .expect("put wasm opt");
        let (bytes, got_meta) = cache.get_wasm_opt("k1").expect("get wasm opt");
        assert_eq!(bytes, b"\0asm\x01\0\0\0");
        assert_eq!(got_meta, meta);
    }

    #[test]
    fn cached_optimization_cannot_override_a_verified_split_with_damaged_bytes() {
        let tmp = tempfile::tempdir().expect("cache");
        let cache = BuildCache::new(tmp.path().into());
        let meta = CachedWasmOptMeta {
            sorted_funcs: Some(1),
            wasm_opt_applied: true,
            has_source_map: true,
        };
        for file in ["route.wasm", "route.wasm.map", "route.meta.json"] {
            cache
                .put_wasm_opt_with_map("route", b"code", Some(b"maps"), &meta)
                .expect("cache");
            assert!(cache.get_wasm_opt_with_map("route").is_some());
            fs::write(tmp.path().join("wasm-opt").join(file), b"oops").expect("damage");
            assert!(cache.get_wasm_opt_with_map("route").is_none());
        }
    }

    #[test]
    fn wasm_opt_fingerprint_includes_feature_flags_and_passes() {
        let opts = WasmOptOptions {
            sort_funcs: false,
            run_wasm_opt: false,
            ..Default::default()
        };
        let fp = wasm_opt_fingerprint(&opts);
        for flag in WASM_OPT_FEATURE_FLAGS {
            assert!(fp.contains(flag), "fingerprint missing feature flag {flag}: {fp}");
        }
        for pass in WASM_OPT_PASSES {
            assert!(fp.contains(pass), "fingerprint missing pass {pass}: {fp}");
        }
    }
}
