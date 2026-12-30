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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedWasmOptMeta {
    pub sorted_funcs: Option<usize>,
    pub wasm_opt_applied: bool,
    #[serde(default)]
    pub has_source_map: bool,
}

/// Ends every [`BuildCache`] entry. The checksum in front of it covers the payload and the name of
/// the entry, so truncated, damaged and misplaced files are misses.
const ENTRY_MARKER: [u8; 8] = *b"NVCACHE1";
const ENTRY_FOOTER_LEN: usize = size_of::<u64>() + ENTRY_MARKER.len();

fn entry_footer(namespace: &str, key: &str, payload: &[u8]) -> [u8; ENTRY_FOOTER_LEN] {
    let mut hash = Xxh64Hasher::new(CACHE_SEED_HI);
    (namespace, key, payload).hash(&mut hash);
    let mut footer = [0; ENTRY_FOOTER_LEN];
    footer[..8].copy_from_slice(&hash.digest().to_le_bytes());
    footer[8..].copy_from_slice(&ENTRY_MARKER);
    footer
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

    /// Reads the bytes stored for `(namespace, key)`. A missing or damaged entry is a miss.
    pub fn get(&self, namespace: &str, key: &str) -> Option<Vec<u8>> {
        let mut entry = read_regular(&self.entry_path(namespace, key))?;
        let payload_len = entry.len().checked_sub(ENTRY_FOOTER_LEN)?;
        let (payload, footer) = entry.split_at(payload_len);
        if footer != entry_footer(namespace, key, payload) {
            return None;
        }
        entry.truncate(payload_len);
        Some(entry)
    }

    /// Atomically stores `bytes` for `(namespace, key)`.
    pub fn put(&self, namespace: &str, key: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.entry_path(namespace, key);
        clear_directory(&path)?;
        write_atomic(&path, &[bytes, &entry_footer(namespace, key, bytes)])
    }

    /// Waits until no other build holds `key`, then holds it until the returned file is dropped.
    /// The system also releases the lock of a killed process.
    pub(crate) fn lock(&self, key: &str) -> io::Result<fs::File> {
        let path = self.entry_path("locks", key);
        clear_directory(&path)?;
        fs::create_dir_all(self.root.join("locks"))?;
        let file = fs::File::options().create(true).truncate(false).write(true).open(path)?;
        file.lock()?;
        Ok(file)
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
        let meta: CachedWasmOptMeta = serde_json::from_slice(&meta_bytes).ok()?;
        let wasm = self.get("wasm-opt", &format!("{key}.wasm"))?;
        let map = if meta.has_source_map {
            Some(self.get("wasm-opt", &format!("{key}.wasm.map"))?)
        } else {
            None
        };
        Some((wasm, map, meta))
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
        let meta_bytes = serde_json::to_vec(meta)?;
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

/// Writes `parts` to a temporary sibling and renames it to `dst`.
pub(crate) fn write_atomic(dst: &Path, parts: &[&[u8]]) -> io::Result<()> {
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
    let written = parts.iter().try_for_each(|part| file.write_all(part));
    drop(file);
    if let Err(err) = written {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    crate::fs_util::atomic_replace_file_io(&tmp, dst)
}

/// The file for which [`write_atomic`] created the temporary file `name`.
pub(crate) fn temporary_target(name: &str) -> Option<&str> {
    let (target, suffix) = name.strip_prefix('.')?.rsplit_once(".tmp-")?;
    let (pid, seq) = suffix.split_once('-')?;
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (number(pid) && number(seq)).then_some(target)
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
    write_atomic(dst, &[bytes])
}

/// [`write_if_changed`] for a file that belongs to the cache, where a directory is damage.
pub(crate) fn store_if_changed(dst: &Path, bytes: &[u8]) -> io::Result<()> {
    clear_directory(dst)?;
    write_if_changed(dst, bytes)
}

/// `false` for a link to a directory.
pub(crate) fn is_directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_dir())
}

fn clear_directory(path: &Path) -> io::Result<()> {
    if is_directory(path) {
        remove_entry(path)?;
    }
    Ok(())
}

/// Removes whatever is at a path of the cache. A link goes away without touching its target, and
/// a concurrent build may have been faster.
pub(crate) fn remove_entry(path: &Path) -> io::Result<()> {
    let removed = path.symlink_metadata().and_then(|meta| {
        if meta.is_dir() {
            fs::remove_dir_all(path)
        } else {
            // Windows removes a link to a directory like a directory.
            fs::remove_file(path).or_else(|err| fs::remove_dir(path).map_err(|_| err))
        }
    });
    match removed {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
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
        cache.put("br", "empty", b"").expect("put");
        assert_eq!(cache.get("br", "empty").as_deref(), Some(&b""[..]));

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
    fn an_entry_is_valid_only_complete_unchanged_and_under_its_own_name() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cache = BuildCache::new(tmp.path().into());
        cache.put("br", "a", b"payload").expect("put");
        let path = tmp.path().join("br/a");
        let good = fs::read(&path).expect("entry");
        for len in 0..good.len() {
            fs::write(&path, &good[..len]).expect("truncate");
            assert_eq!(cache.get("br", "a"), None, "accepted {len} bytes");
        }
        for byte in 0..good.len() {
            let mut bad = good.clone();
            bad[byte] ^= 0x10;
            fs::write(&path, bad).expect("flip");
            assert_eq!(cache.get("br", "a"), None, "accepted a flip in byte {byte}");
        }
        for (namespace, key) in [("br", "b"), ("gz", "a")] {
            fs::create_dir_all(tmp.path().join(namespace)).expect("namespace");
            fs::write(tmp.path().join(namespace).join(key), &good).expect("misplace");
            assert_eq!(cache.get(namespace, key), None);
        }
        // An entry of an unframed cache, and a directory in the way.
        fs::write(&path, b"payload").expect("old format");
        assert_eq!(cache.get("br", "a"), None);
        fs::remove_file(&path).expect("remove");
        fs::create_dir_all(path.join("nested")).expect("directory");
        assert_eq!(cache.get("br", "a"), None);
        cache.put("br", "a", b"payload").expect("replace the directory");
        assert_eq!(fs::read(&path).expect("entry"), good);
    }

    #[test]
    fn only_names_of_atomic_writes_are_temporary() {
        assert_eq!(temporary_target(".app.js.tmp-12-3"), Some("app.js"));
        assert_eq!(temporary_target(".a.tmp-1-2.tmp-12-3"), Some("a.tmp-1-2"));
        for other in ["app.js.tmp-1-2", ".app.js", ".app.tmp-1", ".app.tmp--1", ".app.tmp-1-x"] {
            assert_eq!(temporary_target(other), None, "{other}");
        }
    }

    #[test]
    fn a_lock_is_exclusive_until_it_is_dropped() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cache = BuildCache::new(tmp.path().into());
        let held = cache.lock("a").expect("lock");
        let _other = cache.lock("b").expect("another key");
        let path = tmp.path().join("locks/a");
        let probe = fs::File::options().write(true).open(path).expect("open");
        assert!(probe.try_lock().is_err());
        drop(held);
        probe.try_lock().expect("released");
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
