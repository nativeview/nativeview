//! Bounded ring-buffer recorder and sandbox root registry for `"nv.filesystem"`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::{FilesystemBackend, StandardPathKind};

/// Default bounded ring-buffer capacity for recorded filesystem operations.
pub const DEFAULT_FS_LOG_CAPACITY: usize = 256;

/// Kind of filesystem operation tracked by [`FilesystemDevToolsRecorder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilesystemOpKind {
    Read,
    Write,
    Mkdir,
    Remove,
    List,
    Stat,
}

impl FilesystemOpKind {
    /// Lowercase machine-readable identifier used in snapshots and logs.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Mkdir => "mkdir",
            Self::Remove => "remove",
            Self::List => "list",
            Self::Stat => "stat",
        }
    }

    /// Uppercase badge text displayed in the DevTools operation log.
    #[inline]
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Read => "READ",
            Self::Write => "WRITE",
            Self::Mkdir => "MKDIR",
            Self::Remove => "REMOVE",
            Self::List => "LIST",
            Self::Stat => "STAT",
        }
    }
}

/// One recorded filesystem operation stored in [`FilesystemDevToolsRecorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemOpEntry {
    /// Monotonic 1-based sequence number.
    pub seq: u64,
    /// Operation kind.
    pub kind: FilesystemOpKind,
    /// Target path or logical sandbox URI.
    pub path: String,
    /// Byte count read/written (or reported metadata size).
    pub bytes: u64,
    /// Elapsed operation duration in microseconds.
    pub duration_us: u64,
    /// Error description if the operation failed.
    pub error: Option<String>,
}

/// Named sandbox or standard-path root displayed and enforced by the DevTools plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemRootEntry {
    /// Short label (e.g. `"data"`, `"documents"`, `"workspace"`).
    pub name: String,
    /// Absolute or virtual root path.
    pub path: String,
}

/// Aggregate counters tracked by [`FilesystemDevToolsRecorder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FilesystemStats {
    /// Total operations recorded since creation or last reset.
    pub total_ops: u64,
    /// Total failed operations recorded.
    pub error_count: u64,
    /// Cumulative bytes across recorded operations.
    pub total_bytes: u64,
    /// Number of operations currently retained in the bounded ring buffer.
    pub retained_ops: usize,
    /// Maximum capacity of the ring buffer.
    pub capacity: usize,
}

#[derive(Debug)]
struct RecorderInner {
    capacity: usize,
    next_seq: u64,
    revision: u64,
    total_ops: u64,
    error_count: u64,
    total_bytes: u64,
    roots: Vec<FilesystemRootEntry>,
    entries: VecDeque<FilesystemOpEntry>,
}

/// Thread-safe bounded ring buffer logging filesystem operations and configured sandbox roots.
#[derive(Debug, Clone)]
pub struct FilesystemDevToolsRecorder {
    inner: Arc<Mutex<RecorderInner>>,
}

impl Default for FilesystemDevToolsRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl FilesystemDevToolsRecorder {
    /// Creates a new recorder with [`DEFAULT_FS_LOG_CAPACITY`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_FS_LOG_CAPACITY)
    }

    /// Creates a new recorder retaining at most `capacity` (clamped to `>= 1`) operations.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Arc::new(Mutex::new(RecorderInner {
                capacity: cap,
                next_seq: 1,
                revision: 1,
                total_ops: 0,
                error_count: 0,
                total_bytes: 0,
                roots: Vec::new(),
                entries: VecDeque::with_capacity(cap.min(64)),
            })),
        }
    }

    /// Populates sandbox roots by querying every [`StandardPathKind`] from `backend`.
    #[must_use]
    pub fn with_backend_roots<B: FilesystemBackend>(self, backend: &B) -> Self {
        const KINDS: &[(&str, StandardPathKind)] = &[
            ("data", StandardPathKind::Data),
            ("cache", StandardPathKind::Cache),
            ("config", StandardPathKind::Config),
            ("temp", StandardPathKind::Temp),
            ("documents", StandardPathKind::Documents),
            ("downloads", StandardPathKind::Downloads),
        ];
        for &(name, kind) in KINDS {
            if let Ok(path) = backend.standard_path(kind) {
                self.add_sandbox_root(name, path);
            }
        }
        self
    }

    /// Registers or replaces a named sandbox root visible in DevTools and allowed by `list_dir`/`stat`.
    pub fn add_sandbox_root(&self, name: impl Into<String>, path: impl Into<String>) {
        let name = name.into();
        let path = path.into();
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.roots.iter_mut().find(|r| r.name == name) {
            existing.path = path;
        } else {
            guard.roots.push(FilesystemRootEntry { name, path });
        }
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Returns a cloned snapshot of all registered sandbox roots.
    pub fn sandbox_roots(&self) -> Vec<FilesystemRootEntry> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .roots
            .clone()
    }

    /// Appends an operation to the bounded ring buffer and returns its monotonic sequence number.
    pub fn record(
        &self,
        kind: FilesystemOpKind,
        path: impl Into<String>,
        bytes: u64,
        duration_us: u64,
        error: Option<String>,
    ) -> u64 {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = guard.next_seq;
        guard.next_seq = guard.next_seq.wrapping_add(1).max(1);
        guard.total_ops = guard.total_ops.saturating_add(1);
        guard.total_bytes = guard.total_bytes.saturating_add(bytes);
        if error.is_some() {
            guard.error_count = guard.error_count.saturating_add(1);
        }
        if guard.entries.len() == guard.capacity {
            guard.entries.pop_front();
        }
        guard.entries.push_back(FilesystemOpEntry {
            seq,
            kind,
            path: path.into(),
            bytes,
            duration_us,
            error,
        });
        guard.revision = guard.revision.wrapping_add(1);
        seq
    }

    /// Convenience helper recording a successful read operation.
    pub fn record_read(&self, path: impl Into<String>, bytes: u64, duration_us: u64) -> u64 {
        self.record(FilesystemOpKind::Read, path, bytes, duration_us, None)
    }

    /// Convenience helper recording a successful write operation.
    pub fn record_write(&self, path: impl Into<String>, bytes: u64, duration_us: u64) -> u64 {
        self.record(FilesystemOpKind::Write, path, bytes, duration_us, None)
    }

    /// Convenience helper recording a successful mkdir operation.
    pub fn record_mkdir(&self, path: impl Into<String>, duration_us: u64) -> u64 {
        self.record(FilesystemOpKind::Mkdir, path, 0, duration_us, None)
    }

    /// Convenience helper recording a successful remove operation.
    pub fn record_remove(&self, path: impl Into<String>, duration_us: u64) -> u64 {
        self.record(FilesystemOpKind::Remove, path, 0, duration_us, None)
    }

    /// Convenience helper recording a successful directory listing operation.
    pub fn record_list(&self, path: impl Into<String>, entry_count: u64, duration_us: u64) -> u64 {
        self.record(FilesystemOpKind::List, path, entry_count, duration_us, None)
    }

    /// Convenience helper recording a successful stat operation.
    pub fn record_stat(&self, path: impl Into<String>, size: u64, duration_us: u64) -> u64 {
        self.record(FilesystemOpKind::Stat, path, size, duration_us, None)
    }

    /// Convenience helper recording a failed operation.
    pub fn record_error(
        &self,
        kind: FilesystemOpKind,
        path: impl Into<String>,
        duration_us: u64,
        error: impl Into<String>,
    ) -> u64 {
        self.record(kind, path, 0, duration_us, Some(error.into()))
    }

    /// Returns all currently retained entries in oldest-to-newest order.
    pub fn entries(&self) -> Vec<FilesystemOpEntry> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .cloned()
            .collect()
    }

    /// Returns aggregate operation statistics.
    pub fn stats(&self) -> FilesystemStats {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        FilesystemStats {
            total_ops: guard.total_ops,
            error_count: guard.error_count,
            total_bytes: guard.total_bytes,
            retained_ops: guard.entries.len(),
            capacity: guard.capacity,
        }
    }

    /// Clears the operation ring buffer and resets aggregate counters while preserving sandbox roots.
    pub fn clear(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.entries.clear();
        guard.total_ops = 0;
        guard.error_count = 0;
        guard.total_bytes = 0;
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Monotonic revision bumped on every state mutation.
    pub fn revision(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revision
    }
}
