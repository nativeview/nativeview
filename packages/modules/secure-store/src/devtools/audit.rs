//! Credential metadata tracking, bounded audit log, and [`AuditedSecureStore`] wrapper for
//! [`super::secure_store_devtools_plugin`].

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;

use crate::{MemorySecureStore, SecureStoreBackend};

const DEFAULT_MAX_AUDIT_ENTRIES: usize = 256;
const MAX_PREVIEW_CHARS: usize = 72;

/// Recorded credential operation kind in [`SecureStoreAuditEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecureStoreOp {
    Read,
    Write,
    Delete,
}

impl SecureStoreOp {
    /// Short human-readable label for UI badges and structured snapshots.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "Read",
            Self::Write => "Write",
            Self::Delete => "Delete",
        }
    }
}

/// Typed secret byte length (`#[repr(transparent)]` over `usize`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct SecretByteLen(pub usize);

impl SecretByteLen {
    /// Returns the underlying byte length.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> usize {
        self.0
    }

    /// Returns the underlying byte length.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> usize {
        self.0
    }
}

impl From<usize> for SecretByteLen {
    #[inline(always)]
    fn from(len: usize) -> Self {
        Self(len)
    }
}

impl core::fmt::Display for SecretByteLen {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// One bounded audit log entry recorded by [`AuditedSecureStore`] or [`SecureStoreInspector`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecureStoreAuditEntry {
    pub seq: u64,
    pub op: SecureStoreOp,
    pub service: String,
    pub account: String,
    pub byte_len: SecretByteLen,
    pub succeeded: bool,
    pub detail: String,
}

/// Metadata tracked for one `(service, account)` credential slot (never stores raw secret bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedCredential {
    pub service: String,
    pub account: String,
    pub exists: bool,
    pub byte_len: SecretByteLen,
    pub last_op: SecureStoreOp,
    pub op_count: u64,
}

struct AuditState {
    entries: BTreeMap<(String, String), TrackedCredential>,
    audit: VecDeque<SecureStoreAuditEntry>,
    next_seq: u64,
    max_audit: usize,
}

impl AuditState {
    fn new(max_audit: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            audit: VecDeque::with_capacity(max_audit.min(64)),
            next_seq: 1,
            max_audit: max_audit.max(1),
        }
    }

    fn push_audit(
        &mut self,
        op: SecureStoreOp,
        service: &str,
        account: &str,
        byte_len: usize,
        succeeded: bool,
        detail: String,
    ) {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        if self.audit.len() >= self.max_audit {
            self.audit.pop_front();
        }
        self.audit.push_back(SecureStoreAuditEntry {
            seq,
            op,
            service: service.to_owned(),
            account: account.to_owned(),
            byte_len: SecretByteLen(byte_len),
            succeeded,
            detail,
        });
    }
}

/// Type-erased inspection handle backing [`super::secure_store_devtools_plugin`].
#[derive(Clone)]
pub struct SecureStoreInspector {
    backend: Arc<dyn SecureStoreBackend>,
    state: Arc<Mutex<AuditState>>,
}

impl SecureStoreInspector {
    /// Creates an inspector wrapping `backend` with a bounded audit log of `max_audit` entries.
    pub fn with_capacity(backend: Arc<dyn SecureStoreBackend>, max_audit: usize) -> Self {
        Self {
            backend,
            state: Arc::new(Mutex::new(AuditState::new(max_audit))),
        }
    }

    /// Seeds metadata for an existing `(service, account)` key without recording a fake audit op.
    pub fn track_existing(
        &self,
        service: impl Into<String>,
        account: impl Into<String>,
        byte_len: usize,
    ) {
        let service = service.into();
        let account = account.into();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.entries
            .entry((service.clone(), account.clone()))
            .or_insert(TrackedCredential {
                service,
                account,
                exists: true,
                byte_len: SecretByteLen(byte_len),
                last_op: SecureStoreOp::Write,
                op_count: 0,
            });
    }

    /// Records a `Read` observation into key metadata and the bounded audit log.
    pub fn record_read(
        &self,
        service: &str,
        account: &str,
        result: &Result<Option<Vec<u8>>, NvModStatus>,
    ) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(Some(bytes)) => {
                let len = bytes.len();
                let entry = st
                    .entries
                    .entry((service.to_owned(), account.to_owned()))
                    .or_insert_with(|| TrackedCredential {
                        service: service.to_owned(),
                        account: account.to_owned(),
                        exists: true,
                        byte_len: SecretByteLen(len),
                        last_op: SecureStoreOp::Read,
                        op_count: 0,
                    });
                entry.exists = true;
                entry.byte_len = SecretByteLen(len);
                entry.last_op = SecureStoreOp::Read;
                entry.op_count = entry.op_count.saturating_add(1);
                st.push_audit(
                    SecureStoreOp::Read,
                    service,
                    account,
                    len,
                    true,
                    "hit".to_owned(),
                );
            }
            Ok(None) => {
                if let Some(entry) = st
                    .entries
                    .get_mut(&(service.to_owned(), account.to_owned()))
                {
                    entry.exists = false;
                    entry.byte_len = SecretByteLen(0);
                    entry.last_op = SecureStoreOp::Read;
                    entry.op_count = entry.op_count.saturating_add(1);
                }
                st.push_audit(
                    SecureStoreOp::Read,
                    service,
                    account,
                    0,
                    true,
                    "miss".to_owned(),
                );
            }
            Err(status) => {
                st.push_audit(
                    SecureStoreOp::Read,
                    service,
                    account,
                    0,
                    false,
                    format!("error:{status:?}"),
                );
            }
        }
    }

    /// Records a `Write` observation into key metadata and the bounded audit log.
    pub fn record_write(
        &self,
        service: &str,
        account: &str,
        byte_len: usize,
        result: &Result<(), NvModStatus>,
    ) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(()) => {
                let entry = st
                    .entries
                    .entry((service.to_owned(), account.to_owned()))
                    .or_insert_with(|| TrackedCredential {
                        service: service.to_owned(),
                        account: account.to_owned(),
                        exists: true,
                        byte_len: SecretByteLen(byte_len),
                        last_op: SecureStoreOp::Write,
                        op_count: 0,
                    });
                entry.exists = true;
                entry.byte_len = SecretByteLen(byte_len);
                entry.last_op = SecureStoreOp::Write;
                entry.op_count = entry.op_count.saturating_add(1);
                st.push_audit(
                    SecureStoreOp::Write,
                    service,
                    account,
                    byte_len,
                    true,
                    "stored".to_owned(),
                );
            }
            Err(status) => {
                st.push_audit(
                    SecureStoreOp::Write,
                    service,
                    account,
                    byte_len,
                    false,
                    format!("error:{status:?}"),
                );
            }
        }
    }

    /// Records a `Delete` observation into key metadata and the bounded audit log.
    pub fn record_delete(
        &self,
        service: &str,
        account: &str,
        result: &Result<bool, NvModStatus>,
    ) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(deleted) => {
                if let Some(entry) = st
                    .entries
                    .get_mut(&(service.to_owned(), account.to_owned()))
                {
                    entry.exists = false;
                    entry.byte_len = SecretByteLen(0);
                    entry.last_op = SecureStoreOp::Delete;
                    entry.op_count = entry.op_count.saturating_add(1);
                } else {
                    st.entries.insert(
                        (service.to_owned(), account.to_owned()),
                        TrackedCredential {
                            service: service.to_owned(),
                            account: account.to_owned(),
                            exists: false,
                            byte_len: SecretByteLen(0),
                            last_op: SecureStoreOp::Delete,
                            op_count: 1,
                        },
                    );
                }
                let detail = if *deleted { "deleted" } else { "not_found" };
                st.push_audit(
                    SecureStoreOp::Delete,
                    service,
                    account,
                    0,
                    true,
                    detail.to_owned(),
                );
            }
            Err(status) => {
                st.push_audit(
                    SecureStoreOp::Delete,
                    service,
                    account,
                    0,
                    false,
                    format!("error:{status:?}"),
                );
            }
        }
    }

    /// Deletes `(service, account)` through the wrapped backend and records the audit entry.
    pub fn delete_credential(&self, service: &str, account: &str) -> Result<bool, String> {
        let res = self.backend.delete(service, account);
        self.record_delete(service, account, &res);
        res.map_err(|status| format!("secure store delete failed: {status:?}"))
    }

    /// Clears the bounded audit log and returns the number of cleared entries.
    pub fn clear_audit(&self) -> usize {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let n = st.audit.len();
        st.audit.clear();
        n
    }

    /// Reads a live bounded value preview on demand for explicitly revealed UI rows.
    pub(crate) fn reveal_preview(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<(usize, String)>, String> {
        match self.backend.get(service, account) {
            Ok(Some(bytes)) => {
                let len = bytes.len();
                let preview = format_secret_preview(&bytes, MAX_PREVIEW_CHARS);
                Ok(Some((len, preview)))
            }
            Ok(None) => Ok(None),
            Err(status) => Err(format!("read failed ({status:?})")),
        }
    }

    pub(crate) fn capture_snapshot(&self, service_filter: Option<&str>) -> SecureStoreSnapshot {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut services: Vec<String> = st.entries.keys().map(|(svc, _)| svc.clone()).collect();
        services.sort();
        services.dedup();

        let total_keys = st.entries.len();
        let active_keys = st.entries.values().filter(|c| c.exists).count();
        let entries: Vec<TrackedCredential> = st
            .entries
            .values()
            .filter(|c| service_filter.is_none_or(|f| f == c.service))
            .cloned()
            .collect();
        let audit: Vec<SecureStoreAuditEntry> = st.audit.iter().rev().cloned().collect();

        SecureStoreSnapshot {
            services,
            total_keys,
            active_keys,
            entries,
            audit,
        }
    }
}

/// Auditing [`SecureStoreBackend`] wrapper that transparently records key metadata and bounded
/// operation history for [`super::secure_store_devtools_plugin`].
///
/// Implements [`Clone`] and [`SecureStoreBackend`], so it drops directly into `KeychainVault`
/// (`KeychainVault::open_or_create(audited.clone(), "com.example.app", "master")`) while sharing
/// live telemetry with DevTools.
pub struct AuditedSecureStore<B: SecureStoreBackend + 'static = MemorySecureStore> {
    backend: Arc<B>,
    inspector: SecureStoreInspector,
}

impl<B: SecureStoreBackend + 'static> Clone for AuditedSecureStore<B> {
    fn clone(&self) -> Self {
        Self {
            backend: Arc::clone(&self.backend),
            inspector: self.inspector.clone(),
        }
    }
}

impl<B: SecureStoreBackend + 'static> AuditedSecureStore<B> {
    /// Wraps `backend` with the default bounded audit log capacity (`256` entries).
    pub fn new(backend: B) -> Self {
        Self::with_audit_capacity(backend, DEFAULT_MAX_AUDIT_ENTRIES)
    }

    /// Wraps `backend` with an explicit bounded audit log capacity.
    pub fn with_audit_capacity(backend: B, max_audit: usize) -> Self {
        let backend = Arc::new(backend);
        let dyn_backend: Arc<dyn SecureStoreBackend> =
            Arc::clone(&backend) as Arc<dyn SecureStoreBackend>;
        let inspector = SecureStoreInspector::with_capacity(dyn_backend, max_audit);
        Self { backend, inspector }
    }

    /// Returns a cloneable [`SecureStoreInspector`] for passing to
    /// [`super::secure_store_devtools_plugin`].
    #[must_use]
    pub fn inspector(&self) -> SecureStoreInspector {
        self.inspector.clone()
    }

    /// Borrows the underlying backend.
    #[must_use]
    pub fn inner(&self) -> &B {
        &self.backend
    }
}

impl<B: SecureStoreBackend + 'static> SecureStoreBackend for AuditedSecureStore<B> {
    fn get(&self, service: &str, account: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        let res = self.backend.get(service, account);
        self.inspector.record_read(service, account, &res);
        res
    }

    fn set(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), NvModStatus> {
        let res = self.backend.set(service, account, secret);
        self.inspector.record_write(service, account, secret.len(), &res);
        res
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool, NvModStatus> {
        let res = self.backend.delete(service, account);
        self.inspector.record_delete(service, account, &res);
        res
    }
}

impl<B: SecureStoreBackend + 'static> From<AuditedSecureStore<B>> for SecureStoreInspector {
    fn from(store: AuditedSecureStore<B>) -> Self {
        store.inspector
    }
}

impl From<Arc<MemorySecureStore>> for SecureStoreInspector {
    fn from(store: Arc<MemorySecureStore>) -> Self {
        let existing = store.snapshot_key_sizes();
        let dyn_backend: Arc<dyn SecureStoreBackend> = store;
        let inspector = Self::with_capacity(dyn_backend, DEFAULT_MAX_AUDIT_ENTRIES);
        for (svc, acc, len) in existing {
            inspector.track_existing(svc, acc, len);
        }
        inspector
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SecureStoreSnapshot {
    pub(crate) services: Vec<String>,
    pub(crate) total_keys: usize,
    pub(crate) active_keys: usize,
    pub(crate) entries: Vec<TrackedCredential>,
    pub(crate) audit: Vec<SecureStoreAuditEntry>,
}

pub(crate) fn mask_secret_preview(exists: bool, byte_len: usize) -> String {
    if !exists {
        "(deleted)".to_owned()
    } else {
        format!("•••••••• ({byte_len} B)")
    }
}

fn format_secret_preview(bytes: &[u8], max_chars: usize) -> String {
    if bytes.is_empty() {
        return "(empty)".to_owned();
    }
    if let Ok(text) = core::str::from_utf8(bytes)
        && text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
    {
        let mut out = String::new();
        for (idx, ch) in text.chars().enumerate() {
            if idx >= max_chars {
                out.push_str("...");
                break;
            }
            match ch {
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                other => out.push(other),
            }
        }
        return out;
    }
    let max_bytes = (max_chars / 2).max(8);
    let mut hex = String::from("0x");
    for &b in bytes.iter().take(max_bytes) {
        use core::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    if bytes.len() > max_bytes {
        hex.push_str("...");
    }
    hex
}
