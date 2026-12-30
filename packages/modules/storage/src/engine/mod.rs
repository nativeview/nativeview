//! Crash-safe append-only binary KV WAL persistence engine backed by `nativeview-codec` and `nativeview-hash`.

use std::collections::BTreeMap;
use std::ops::Bound;

#[cfg(not(target_arch = "wasm32"))]
use std::fs::{self, File, OpenOptions};
#[cfg(not(target_arch = "wasm32"))]
use std::io::{Read, Seek, SeekFrom, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

use nativeview_codec::ByteWriter;

pub use crate::wal::{
    STORAGE_WAL_COMMIT_MARKER, STORAGE_WAL_FILE_EXT, STORAGE_WAL_HEADER_LEN, STORAGE_WAL_MAGIC,
    STORAGE_WAL_VERSION,
};
use crate::wal::{
    encode_file_header, encode_record_frame_into, replay_wal_buffer, stream_compacted_entries,
    KIND_BATCH, KIND_DELETE, KIND_PUT,
};
use crate::{
    validate_batch, validate_key, validate_value, CompactStats, StorageEntry, StorageError,
    StorageOpenInfo, StorageWriteOp, MAX_BATCH_OPS,
};

mod manager;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

pub use self::manager::KvStoreManager;
#[cfg(unix)]
use self::manager::sync_parent_dir;
#[cfg(not(target_arch = "wasm32"))]
use self::manager::{temp_compact_path, write_compacted_temp};

enum LogBackend {
    Memory(Vec<u8>),
    #[cfg(not(target_arch = "wasm32"))]
    Disk {
        path: PathBuf,
        file: Option<File>,
        byte_len: u64,
        exclude_from_backup: bool,
    },
}

/// Crash-safe append-only WAL binary KV store supporting both disk and in-memory modes.
pub struct KvStore {
    next_seq: u64,
    recovered_torn_tail: bool,
    entries: BTreeMap<Vec<u8>, Vec<u8>>,
    backend: LogBackend,
}

impl KvStore {
    /// Opens a fresh in-memory WAL KV store.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            next_seq: 1,
            recovered_torn_tail: false,
            entries: BTreeMap::new(),
            backend: LogBackend::Memory(encode_file_header().to_vec()),
        }
    }

    /// Replays and opens an in-memory WAL KV store from an existing WAL byte buffer.
    pub fn open_from_memory_log(mut bytes: Vec<u8>) -> Result<Self, StorageError> {
        if bytes.is_empty() {
            return Ok(Self::in_memory());
        }
        let replay = replay_wal_buffer(&bytes)?;
        if replay.valid_len < bytes.len() {
            bytes.truncate(replay.valid_len);
        }
        Ok(Self {
            next_seq: replay.last_seq.saturating_add(1),
            recovered_torn_tail: replay.recovered_torn_tail,
            entries: replay.entries,
            backend: LogBackend::Memory(bytes),
        })
    }

    /// Opens or creates a crash-safe WAL KV store directly at `path` (defaulting backup exclusion
    /// from Apple's `NvStorageExcludeFromBackup` `Info.plist` key).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open_with_backup_exclusion(path, crate::backup::apple_info_plist_exclude_from_backup())
    }

    /// Opens or creates a crash-safe WAL KV store at `path`, optionally marking the parent
    /// directory and WAL file with Apple's `NSURLIsExcludedFromBackupKey`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_with_backup_exclusion(
        path: impl AsRef<Path>,
        exclude_from_backup: bool,
    ) -> Result<Self, StorageError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
            if exclude_from_backup {
                let _ = crate::backup::set_excluded_from_backup(parent, true);
            }
        }

        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;

        if exclude_from_backup {
            let _ = crate::backup::set_excluded_from_backup(&path, true);
        }

        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;

        if bytes.is_empty() {
            let hdr = encode_file_header();
            file.write_all(&hdr)?;
            file.sync_all()?;
            #[cfg(unix)]
            sync_parent_dir(&path)?;
            return Ok(Self {
                next_seq: 1,
                recovered_torn_tail: false,
                entries: BTreeMap::new(),
                backend: LogBackend::Disk {
                    path,
                    file: Some(file),
                    byte_len: STORAGE_WAL_HEADER_LEN as u64,
                    exclude_from_backup,
                },
            });
        }

        let replay = replay_wal_buffer(&bytes)?;
        let valid_len = replay.valid_len as u64;
        if replay.recovered_torn_tail {
            file.set_len(valid_len)?;
            file.sync_all()?;
        }
        file.seek(SeekFrom::End(0))?;

        Ok(Self {
            next_seq: replay.last_seq.saturating_add(1),
            recovered_torn_tail: replay.recovered_torn_tail,
            entries: replay.entries,
            backend: LogBackend::Disk {
                path,
                file: Some(file),
                byte_len: valid_len,
                exclude_from_backup,
            },
        })
    }

    #[must_use]
    pub fn open_info(&self) -> StorageOpenInfo {
        StorageOpenInfo {
            key_count: self.entries.len() as u64,
            log_bytes: self.log_bytes(),
            recovered_torn_tail: self.recovered_torn_tail,
        }
    }

    #[must_use]
    pub fn log_bytes(&self) -> u64 {
        match &self.backend {
            LogBackend::Memory(buf) => buf.len() as u64,
            #[cfg(not(target_arch = "wasm32"))]
            LogBackend::Disk { byte_len, .. } => *byte_len,
        }
    }

    /// Number of committed WAL frames appended since open/compaction.
    #[must_use]
    pub const fn wal_frame_count(&self) -> u64 {
        self.next_seq.saturating_sub(1)
    }

    #[must_use]
    pub fn memory_log_bytes(&self) -> Option<&[u8]> {
        match &self.backend {
            LogBackend::Memory(buf) => Some(buf),
            #[cfg(not(target_arch = "wasm32"))]
            LogBackend::Disk { .. } => None,
        }
    }

    /// Zero-copy borrowed lookup for `key`.
    pub fn get_ref(&self, key: &[u8]) -> Result<Option<&[u8]>, StorageError> {
        validate_key(key)?;
        Ok(self.entries.get(key).map(Vec::as_slice))
    }

    /// Builds synchronous `(load, save)` counter callbacks backed by a caller-owned
    /// `Rc<RefCell<KvStore>>`, keeping direct handle access for [`Self::compact`], metrics, or
    /// unrelated keys on the owning thread.
    ///
    /// Missing counters start at zero. Invalid keys, malformed values, or active borrow conflicts
    /// fail the read (`None`) instead of pretending to be missing; failed writes return `false`.
    /// Each successful write stores exactly four little-endian bytes.
    pub fn shared_counter_store(
        store: std::rc::Rc<std::cell::RefCell<Self>>,
        key: impl Fn(&str) -> String + Clone,
    ) -> (impl Fn(&str) -> Option<u32>, impl Fn(&str, u32) -> bool) {
        let reader = std::rc::Rc::clone(&store);
        let read_key = key.clone();
        let load = move |name: &str| {
            let key = read_key(name);
            let db = reader.try_borrow().ok()?;
            match db.get_ref(key.as_bytes()).ok()? {
                None => Some(0),
                Some(bytes) => Some(u32::from_le_bytes(bytes.try_into().ok()?)),
            }
        };
        let save = move |name: &str, count: u32| {
            let key = key(name);
            store.try_borrow_mut().is_ok_and(|mut db| {
                db.put(key.as_bytes(), &count.to_le_bytes()).is_ok()
            })
        };
        (load, save)
    }

    /// Turn this WAL into synchronous `(load, save)` callbacks for named counters.
    /// Both callbacks share the same store; use [`Self::shared_counter_store`] when you also
    /// need [`Self::compact`] or direct store access while the callbacks are live.
    /// The key function determines the namespace, for example
    /// `db.into_counter_store(nativeview_motion::visit_key)` for a `VisitDecayContext`.
    ///
    /// Missing counters start at zero. Invalid keys or values fail the read instead
    /// of pretending to be missing. A failed write returns false. Each successful
    /// write stores exactly four little-endian bytes.
    pub fn into_counter_store(
        self,
        key: impl Fn(&str) -> String + Clone,
    ) -> (impl Fn(&str) -> Option<u32>, impl Fn(&str, u32) -> bool) {
        Self::shared_counter_store(std::rc::Rc::new(std::cell::RefCell::new(self)), key)
    }

    /// Owned lookup cloning the stored value for `key`.
    pub fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.get_ref(key)?.map(ToOwned::to_owned))
    }

    pub fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), StorageError> {
        validate_key(key)?;
        validate_value(value)?;
        let mut payload = ByteWriter::with_capacity(8 + key.len() + value.len());
        payload.write_bytes(key)?;
        payload.write_bytes(value)?;
        let seq = self.next_seq;
        let mut frame = Vec::new();
        encode_record_frame_into(&mut frame, KIND_PUT, seq, payload.as_slice())?;
        self.append_frame(&frame)?;
        self.next_seq = seq.saturating_add(1);
        self.entries.insert(key.to_vec(), value.to_vec());
        Ok(())
    }

    pub fn delete(&mut self, key: &[u8]) -> Result<bool, StorageError> {
        validate_key(key)?;
        if !self.entries.contains_key(key) {
            return Ok(false);
        }
        let mut payload = ByteWriter::with_capacity(4 + key.len());
        payload.write_bytes(key)?;
        let seq = self.next_seq;
        let mut frame = Vec::new();
        encode_record_frame_into(&mut frame, KIND_DELETE, seq, payload.as_slice())?;
        self.append_frame(&frame)?;
        self.next_seq = seq.saturating_add(1);
        self.entries.remove(key);
        Ok(true)
    }

    #[must_use]
    pub fn scan_prefix(&self, prefix: &[u8], limit: u32) -> Vec<StorageEntry> {
        let cap = (limit as usize).min(MAX_BATCH_OPS);
        if cap == 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (k, v) in self
            .entries
            .range::<[u8], _>((Bound::Included(prefix), Bound::Unbounded))
        {
            if !k.starts_with(prefix) {
                break;
            }
            out.push(StorageEntry {
                key: k.clone(),
                value: v.clone(),
            });
            if out.len() >= cap {
                break;
            }
        }
        out
    }

    /// Scans entries in `[start, end)` in lexicographical byte order up to `limit.min(MAX_BATCH_OPS)`.
    #[must_use]
    pub fn scan_range(
        &self,
        start: Option<&[u8]>,
        end: Option<&[u8]>,
        limit: u32,
    ) -> Vec<StorageEntry> {
        let cap = (limit as usize).min(MAX_BATCH_OPS);
        if cap == 0 || matches!((start, end), (Some(s), Some(e)) if s >= e) {
            return Vec::new();
        }
        let lo = start.map_or(Bound::Unbounded, Bound::Included);
        let hi = end.map_or(Bound::Unbounded, Bound::Excluded);
        let mut out = Vec::new();
        for (k, v) in self.entries.range::<[u8], _>((lo, hi)) {
            out.push(StorageEntry {
                key: k.clone(),
                value: v.clone(),
            });
            if out.len() >= cap {
                break;
            }
        }
        out
    }

    /// Counts live keys matching `prefix` without cloning values.
    #[must_use]
    pub fn count_prefix(&self, prefix: &[u8]) -> u64 {
        let mut count = 0u64;
        for (k, _) in self
            .entries
            .range::<[u8], _>((Bound::Included(prefix), Bound::Unbounded))
        {
            if !k.starts_with(prefix) {
                break;
            }
            count = count.saturating_add(1);
        }
        count
    }

    /// Lists up to `limit.min(MAX_BATCH_OPS)` keys matching `prefix` without cloning values.
    #[must_use]
    pub fn keys_with_prefix(&self, prefix: &[u8], limit: u32) -> Vec<Vec<u8>> {
        let cap = (limit as usize).min(MAX_BATCH_OPS);
        if cap == 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (k, _) in self
            .entries
            .range::<[u8], _>((Bound::Included(prefix), Bound::Unbounded))
        {
            if !k.starts_with(prefix) {
                break;
            }
            out.push(k.clone());
            if out.len() >= cap {
                break;
            }
        }
        out
    }

    pub fn commit_batch(&mut self, ops: &[StorageWriteOp]) -> Result<(), StorageError> {
        validate_batch(ops)?;
        if ops.is_empty() {
            return Ok(());
        }
        let mut payload = ByteWriter::with_capacity(4 + ops.len() * 16);
        payload.write_u32(ops.len() as u32);
        for op in ops {
            match op {
                StorageWriteOp::Put { key, value } => {
                    payload.write_u8(KIND_PUT);
                    payload.write_bytes(key)?;
                    payload.write_bytes(value)?;
                }
                StorageWriteOp::Delete { key } => {
                    payload.write_u8(KIND_DELETE);
                    payload.write_bytes(key)?;
                }
            }
        }
        let seq = self.next_seq;
        let mut frame = Vec::new();
        encode_record_frame_into(&mut frame, KIND_BATCH, seq, payload.as_slice())?;
        self.append_frame(&frame)?;
        self.next_seq = seq.saturating_add(1);
        for op in ops {
            match op {
                StorageWriteOp::Put { key, value } => {
                    self.entries.insert(key.clone(), value.clone());
                }
                StorageWriteOp::Delete { key } => {
                    self.entries.remove(key);
                }
            }
        }
        Ok(())
    }

    pub fn compact(&mut self) -> Result<CompactStats, StorageError> {
        let bytes_before = self.log_bytes();
        let (next_seq, bytes_after) = match &mut self.backend {
            LogBackend::Memory(buf) => {
                let mut compacted =
                    Vec::with_capacity(STORAGE_WAL_HEADER_LEN + self.entries.len() * 48);
                let (seq, written) = stream_compacted_entries(&self.entries, &mut compacted)?;
                *buf = compacted;
                (seq, written)
            }
            #[cfg(not(target_arch = "wasm32"))]
            LogBackend::Disk {
                path,
                file,
                byte_len,
                exclude_from_backup,
            } => {
                let tmp_path = temp_compact_path(path);
                let (seq, written) = match write_compacted_temp(&tmp_path, &self.entries) {
                    Ok(pair) => pair,
                    Err(err) => {
                        let _ = fs::remove_file(&tmp_path);
                        return Err(err);
                    }
                };

                if *exclude_from_backup {
                    // Mark the replacement inode BEFORE atomic rename so there is zero window
                    // where the live WAL file exists without `NSURLIsExcludedFromBackupKey`.
                    let _ = crate::backup::set_excluded_from_backup(&tmp_path, true);
                }

                // Close the live handle BEFORE renaming so Windows does not reject the atomic
                // replace with a sharing violation and POSIX never keeps writing to an unlinked
                // old inode if reopen subsequently fails.
                *file = None;

                if let Err(err) = fs::rename(&tmp_path, &*path) {
                    let _ = fs::remove_file(&tmp_path);
                    if let Ok(mut restored) =
                        OpenOptions::new().read(true).write(true).open(&*path)
                        && restored.seek(SeekFrom::Start(*byte_len)).is_ok()
                    {
                        *file = Some(restored);
                    }
                    return Err(err.into());
                }

                #[cfg(unix)]
                sync_parent_dir(path)?;

                let mut reopened = OpenOptions::new().read(true).write(true).open(&*path)?;
                reopened.seek(SeekFrom::End(0))?;
                *file = Some(reopened);
                *byte_len = written;
                (seq, written)
            }
        };

        self.next_seq = next_seq;
        self.recovered_torn_tail = false;

        Ok(CompactStats {
            live_keys: self.entries.len() as u64,
            bytes_before,
            bytes_after,
        })
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn entries_map(&self) -> &BTreeMap<Vec<u8>, Vec<u8>> {
        &self.entries
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn clear_all(&mut self) -> Result<usize, StorageError> {
        let keys: Vec<Vec<u8>> = self.entries.keys().cloned().collect();
        let total = keys.len();
        for chunk in keys.chunks(MAX_BATCH_OPS.max(1)) {
            let ops: Vec<StorageWriteOp> = chunk
                .iter()
                .cloned()
                .map(|key| StorageWriteOp::Delete { key })
                .collect();
            self.commit_batch(&ops)?;
        }
        Ok(total)
    }

    fn append_frame(&mut self, frame: &[u8]) -> Result<(), StorageError> {
        match &mut self.backend {
            LogBackend::Memory(buf) => {
                buf.extend_from_slice(frame);
                Ok(())
            }
            #[cfg(not(target_arch = "wasm32"))]
            LogBackend::Disk {
                path,
                file,
                byte_len,
                ..
            } => {
                let Some(f) = file.as_mut() else {
                    return Err(StorageError::Io(format!(
                        "storage file {} is closed after a prior fatal I/O error",
                        path.display()
                    )));
                };
                if let Err(err) = f.write_all(frame).and_then(|()| f.sync_data()) {
                    // Roll back any partial/unsynced tail so later writes never append past torn
                    // bytes and lose committed records on reopen. If rollback itself fails, poison
                    // the handle (`*file = None`) so subsequent writes fail cleanly instead of
                    // creating mid-log corruption.
                    if f.set_len(*byte_len)
                        .and_then(|()| f.seek(SeekFrom::Start(*byte_len)))
                        .is_err()
                    {
                        *file = None;
                    }
                    return Err(err.into());
                }
                *byte_len = byte_len.saturating_add(frame.len() as u64);
                Ok(())
            }
        }
    }
}
