//! Key-verified, lock-serialized on-disk `.nvcache` bucket persistence and total-capacity eviction.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use minicbor::{Decode, Encode};
use nativeview_hash::xxh64;

use super::store::CachedEntry;

#[derive(Debug, Clone, Encode, Decode)]
struct DiskCacheBucket {
    #[n(0)]
    key: String,
    #[n(1)]
    entries: Vec<CachedEntry>,
}

pub(super) fn disk_path_for(dir: &Path, key: &str) -> PathBuf {
    let hash = xxh64(key.as_bytes(), 0x4E56_4341_4348_4531);
    dir.join(format!("{hash:016x}.nvcache"))
}

pub(super) fn load_disk_key(dir: &Path, key: &str) -> Option<Vec<CachedEntry>> {
    let path = disk_path_for(dir, key);
    let bytes = std::fs::read(path).ok()?;
    let bucket = minicbor::decode::<DiskCacheBucket>(&bytes).ok()?;
    if bucket.key != key {
        return None;
    }
    Some(bucket.entries)
}

pub(super) fn upsert_disk_entry(
    dir: &Path,
    disk_capacity_bytes: u64,
    tmp_nonce: &AtomicU64,
    key: &str,
    entry: CachedEntry,
) {
    let mut entries = load_disk_key(dir, key).unwrap_or_default();
    if let Some(pos) = entries
        .iter()
        .position(|existing| existing.vary_headers == entry.vary_headers)
    {
        entries[pos] = entry;
    } else {
        entries.push(entry);
    }

    let bucket = DiskCacheBucket {
        key: key.to_owned(),
        entries,
    };
    let Ok(encoded) = minicbor::to_vec(&bucket) else {
        return;
    };
    if encoded.len() as u64 > disk_capacity_bytes {
        return;
    }

    let path = disk_path_for(dir, key);
    let nonce = tmp_nonce.fetch_add(1, Ordering::Relaxed);
    let hash = xxh64(key.as_bytes(), 0x4E56_4341_4348_4531);
    let tmp = dir.join(format!("{hash:016x}.{nonce}.nvcache.tmp"));
    if std::fs::write(&tmp, &encoded).is_ok() {
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        enforce_disk_capacity(dir, disk_capacity_bytes, &path);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

pub(super) fn remove_disk_key(dir: &Path, key: &str) {
    let path = disk_path_for(dir, key);
    let _ = std::fs::remove_file(path);
}

pub(super) fn clear_disk_dir(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().is_some_and(|e| e == "nvcache" || e == "tmp") {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

fn enforce_disk_capacity(dir: &Path, disk_capacity_bytes: u64, keep_path: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total = 0u64;
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.extension().is_some_and(|e| e == "nvcache") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total = total.saturating_add(len);
        files.push((p, len, mtime));
    }
    if total <= disk_capacity_bytes {
        return;
    }
    // Evict oldest files first (keeping the freshly written entry last).
    files.sort_by(|a, b| {
        let a_keep = a.0 == keep_path;
        let b_keep = b.0 == keep_path;
        a_keep.cmp(&b_keep).then_with(|| a.2.cmp(&b.2))
    });
    for (p, len, _) in files {
        if total <= disk_capacity_bytes {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}
