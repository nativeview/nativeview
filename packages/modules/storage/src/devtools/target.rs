//! Target store handles, live snapshot collection, and mutation helpers for
//! [`super::storage_devtools_plugin`].

use std::sync::{Arc, Mutex};

use crate::{
    validate_namespace, KvStore, KvStoreManager, StorageBackend, StorageWriteOp, MAX_BATCH_OPS,
};

pub(crate) const DEFAULT_NAMESPACE: &str = "default";
pub(crate) const MAX_SNAPSHOT_ENTRIES: usize = 512;
pub(crate) const MAX_PREVIEW_CHARS: usize = 96;

/// Target store handle inspected and mutated by [`super::storage_devtools_plugin`].
#[derive(Clone)]
pub enum StorageDevToolsTarget {
    /// Inspects a single [`KvStore`] displayed under `namespace`.
    Store {
        namespace: String,
        store: Arc<Mutex<KvStore>>,
    },
    /// Inspects every open namespace inside a [`KvStoreManager`].
    Manager(Arc<Mutex<KvStoreManager>>),
    /// Inspects a generic [`StorageBackend`] across a tracked set of namespaces.
    Backend {
        backend: Arc<dyn StorageBackend>,
        namespaces: Arc<Mutex<Vec<String>>>,
    },
}

impl StorageDevToolsTarget {
    /// Creates a target inspecting a single [`KvStore`] under a custom namespace label.
    pub fn store(namespace: impl Into<String>, store: Arc<Mutex<KvStore>>) -> Self {
        Self::Store {
            namespace: namespace.into(),
            store,
        }
    }

    /// Creates a target inspecting all namespaces managed by a [`KvStoreManager`].
    pub fn manager(manager: Arc<Mutex<KvStoreManager>>) -> Self {
        Self::Manager(manager)
    }

    /// Creates a target inspecting any [`StorageBackend`] across an initial list of namespaces.
    pub fn backend<B: StorageBackend + 'static>(
        backend: Arc<B>,
        namespaces: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let mut ns: Vec<String> = namespaces.into_iter().map(Into::into).collect();
        if ns.is_empty() {
            ns.push(DEFAULT_NAMESPACE.to_owned());
        }
        ns.sort();
        ns.dedup();
        Self::Backend {
            backend,
            namespaces: Arc::new(Mutex::new(ns)),
        }
    }

    fn record_backend_namespace(&self, ns: &str) {
        if let Self::Backend { namespaces, .. } = self {
            let mut guard = namespaces.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.iter().any(|existing| existing == ns) {
                guard.push(ns.to_owned());
                guard.sort();
            }
        }
    }

    fn default_namespace_name(&self) -> String {
        match self {
            Self::Store { namespace, .. } => namespace.clone(),
            Self::Manager(mgr) => {
                let guard = mgr.lock().unwrap_or_else(|e| e.into_inner());
                if guard.stores_map().contains_key(DEFAULT_NAMESPACE) {
                    DEFAULT_NAMESPACE.to_owned()
                } else {
                    guard
                        .stores_map()
                        .keys()
                        .next()
                        .cloned()
                        .unwrap_or_else(|| DEFAULT_NAMESPACE.to_owned())
                }
            }
            Self::Backend { namespaces, .. } => {
                let guard = namespaces.lock().unwrap_or_else(|e| e.into_inner());
                guard
                    .first()
                    .cloned()
                    .unwrap_or_else(|| DEFAULT_NAMESPACE.to_owned())
            }
        }
    }

    pub(crate) fn capture_snapshot(&self, namespace_filter: Option<&str>) -> StorageSnapshot {
        let mut namespaces = Vec::new();
        let mut entries = Vec::new();
        let mut total_keys = 0usize;
        let mut total_bytes = 0u64;
        let mut total_wal_bytes: Option<u64> = None;

        match self {
            Self::Store { namespace, store } => {
                let guard = store.lock().unwrap_or_else(|e| e.into_inner());
                let (summary, rows) =
                    inspect_kv_store(namespace, &guard, namespace_filter, MAX_SNAPSHOT_ENTRIES);
                total_keys = summary.key_count;
                total_bytes = summary.payload_bytes;
                total_wal_bytes = summary.wal_bytes;
                namespaces.push(summary);
                entries = rows;
            }
            Self::Manager(mgr) => {
                let guard = mgr.lock().unwrap_or_else(|e| e.into_inner());
                let mut wal_sum = 0u64;
                for (ns, store) in guard.stores_map() {
                    let remaining = MAX_SNAPSHOT_ENTRIES.saturating_sub(entries.len());
                    let (summary, mut rows) =
                        inspect_kv_store(ns, store, namespace_filter, remaining);
                    total_keys += summary.key_count;
                    total_bytes = total_bytes.saturating_add(summary.payload_bytes);
                    wal_sum = wal_sum.saturating_add(summary.wal_bytes.unwrap_or(0));
                    namespaces.push(summary);
                    entries.append(&mut rows);
                }
                total_wal_bytes = Some(wal_sum);
            }
            Self::Backend {
                backend,
                namespaces: tracked,
            } => {
                let ns_list = tracked.lock().unwrap_or_else(|e| e.into_inner()).clone();
                for ns in ns_list {
                    let scanned = backend
                        .scan_prefix(&ns, b"", MAX_BATCH_OPS as u32)
                        .unwrap_or_default();
                    let payload_bytes: u64 = scanned
                        .iter()
                        .map(|e| (e.key.len() + e.value.len()) as u64)
                        .sum();
                    let key_count = scanned.len();
                    total_keys += key_count;
                    total_bytes = total_bytes.saturating_add(payload_bytes);
                    namespaces.push(NamespaceSummary {
                        name: ns.clone(),
                        key_count,
                        payload_bytes,
                        wal_bytes: None,
                    });
                    if namespace_filter.is_none_or(|f| f == ns) {
                        for entry in scanned {
                            if entries.len() >= MAX_SNAPSHOT_ENTRIES {
                                break;
                            }
                            entries.push(build_row(&ns, &entry.key, &entry.value));
                        }
                    }
                }
            }
        }

        StorageSnapshot {
            namespaces,
            total_keys,
            total_bytes,
            total_wal_bytes,
            entries,
        }
    }

    pub(crate) fn get_key(
        &self,
        namespace: Option<&str>,
        key: &[u8],
    ) -> Result<(String, Option<Vec<u8>>), String> {
        let ns = namespace
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.default_namespace_name());
        match self {
            Self::Store {
                namespace: s_ns,
                store,
            } => {
                if namespace.is_some_and(|req| req != s_ns) {
                    return Err(format!("unknown namespace `{ns}` (expected `{s_ns}`)"));
                }
                let guard = store.lock().unwrap_or_else(|e| e.into_inner());
                let val = guard.get(key).map_err(|e| e.to_string())?;
                Ok((s_ns.clone(), val))
            }
            Self::Manager(mgr) => {
                validate_namespace(&ns).map_err(|e| e.to_string())?;
                let guard = mgr.lock().unwrap_or_else(|e| e.into_inner());
                let val = match guard.stores_map().get(&ns) {
                    Some(store) => store.get(key).map_err(|e| e.to_string())?,
                    None => None,
                };
                Ok((ns, val))
            }
            Self::Backend { backend, .. } => {
                validate_namespace(&ns).map_err(|e| e.to_string())?;
                self.record_backend_namespace(&ns);
                let val = backend.get(&ns, key).map_err(|e| e.to_string())?;
                Ok((ns, val))
            }
        }
    }

    pub(crate) fn put_key(
        &self,
        namespace: Option<&str>,
        key: &[u8],
        value: &[u8],
    ) -> Result<String, String> {
        let ns = namespace
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.default_namespace_name());
        match self {
            Self::Store {
                namespace: s_ns,
                store,
            } => {
                if namespace.is_some_and(|req| req != s_ns) {
                    return Err(format!("unknown namespace `{ns}` (expected `{s_ns}`)"));
                }
                let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                guard.put(key, value).map_err(|e| e.to_string())?;
                Ok(s_ns.clone())
            }
            Self::Manager(mgr) => {
                validate_namespace(&ns).map_err(|e| e.to_string())?;
                let mut guard = mgr.lock().unwrap_or_else(|e| e.into_inner());
                guard
                    .get_or_open(&ns)
                    .map_err(|e| e.to_string())?
                    .put(key, value)
                    .map_err(|e| e.to_string())?;
                Ok(ns)
            }
            Self::Backend { backend, .. } => {
                validate_namespace(&ns).map_err(|e| e.to_string())?;
                backend.put(&ns, key, value).map_err(|e| e.to_string())?;
                self.record_backend_namespace(&ns);
                Ok(ns)
            }
        }
    }

    pub(crate) fn delete_key(
        &self,
        namespace: Option<&str>,
        key: &[u8],
    ) -> Result<(String, bool), String> {
        let ns = namespace
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.default_namespace_name());
        match self {
            Self::Store {
                namespace: s_ns,
                store,
            } => {
                if namespace.is_some_and(|req| req != s_ns) {
                    return Err(format!("unknown namespace `{ns}` (expected `{s_ns}`)"));
                }
                let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                let deleted = guard.delete(key).map_err(|e| e.to_string())?;
                Ok((s_ns.clone(), deleted))
            }
            Self::Manager(mgr) => {
                validate_namespace(&ns).map_err(|e| e.to_string())?;
                let mut guard = mgr.lock().unwrap_or_else(|e| e.into_inner());
                let deleted = match guard.stores_map_mut().get_mut(&ns) {
                    Some(store) => store.delete(key).map_err(|e| e.to_string())?,
                    None => false,
                };
                Ok((ns, deleted))
            }
            Self::Backend { backend, .. } => {
                validate_namespace(&ns).map_err(|e| e.to_string())?;
                let deleted = backend.delete(&ns, key).map_err(|e| e.to_string())?;
                Ok((ns, deleted))
            }
        }
    }

    pub(crate) fn clear_namespace(&self, namespace: Option<&str>) -> Result<(String, usize), String> {
        match self {
            Self::Store {
                namespace: s_ns,
                store,
            } => {
                if namespace.is_some_and(|req| req != s_ns) {
                    return Err(format!(
                        "unknown namespace `{}` (expected `{s_ns}`)",
                        namespace.unwrap_or_default()
                    ));
                }
                let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                let cleared = guard.clear_all().map_err(|e| e.to_string())?;
                Ok((s_ns.clone(), cleared))
            }
            Self::Manager(mgr) => {
                let mut guard = mgr.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(ns) = namespace {
                    validate_namespace(ns).map_err(|e| e.to_string())?;
                    let cleared = match guard.stores_map_mut().get_mut(ns) {
                        Some(store) => store.clear_all().map_err(|e| e.to_string())?,
                        None => 0,
                    };
                    Ok((ns.to_owned(), cleared))
                } else {
                    let mut total = 0usize;
                    for store in guard.stores_map_mut().values_mut() {
                        total += store.clear_all().map_err(|e| e.to_string())?;
                    }
                    Ok(("*".to_owned(), total))
                }
            }
            Self::Backend {
                backend,
                namespaces: tracked,
            } => {
                let targets = if let Some(ns) = namespace {
                    validate_namespace(ns).map_err(|e| e.to_string())?;
                    vec![ns.to_owned()]
                } else {
                    tracked.lock().unwrap_or_else(|e| e.into_inner()).clone()
                };
                let mut total = 0usize;
                for ns in &targets {
                    let entries = backend
                        .scan_prefix(ns, b"", MAX_BATCH_OPS as u32)
                        .map_err(|e| e.to_string())?;
                    total += entries.len();
                    for chunk in entries.chunks(MAX_BATCH_OPS.max(1)) {
                        let ops: Vec<StorageWriteOp> = chunk
                            .iter()
                            .map(|e| StorageWriteOp::Delete { key: e.key.clone() })
                            .collect();
                        backend.commit_batch(ns, &ops).map_err(|e| e.to_string())?;
                    }
                }
                Ok((namespace.unwrap_or("*").to_owned(), total))
            }
        }
    }

    pub(crate) fn compact_namespace(
        &self,
        namespace: Option<&str>,
    ) -> Result<(usize, u64, u64), String> {
        match self {
            Self::Store {
                namespace: s_ns,
                store,
            } => {
                if namespace.is_some_and(|req| req != s_ns) {
                    return Err(format!(
                        "unknown namespace `{}` (expected `{s_ns}`)",
                        namespace.unwrap_or_default()
                    ));
                }
                let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                let stats = guard.compact().map_err(|e| e.to_string())?;
                Ok((1, stats.bytes_before, stats.bytes_after))
            }
            Self::Manager(mgr) => {
                let mut guard = mgr.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(ns) = namespace {
                    validate_namespace(ns).map_err(|e| e.to_string())?;
                    if let Some(store) = guard.stores_map_mut().get_mut(ns) {
                        let stats = store.compact().map_err(|e| e.to_string())?;
                        Ok((1, stats.bytes_before, stats.bytes_after))
                    } else {
                        Ok((0, 0, 0))
                    }
                } else {
                    let mut count = 0usize;
                    let mut before = 0u64;
                    let mut after = 0u64;
                    for store in guard.stores_map_mut().values_mut() {
                        let stats = store.compact().map_err(|e| e.to_string())?;
                        count += 1;
                        before = before.saturating_add(stats.bytes_before);
                        after = after.saturating_add(stats.bytes_after);
                    }
                    Ok((count, before, after))
                }
            }
            Self::Backend {
                backend,
                namespaces: tracked,
            } => {
                let targets = if let Some(ns) = namespace {
                    validate_namespace(ns).map_err(|e| e.to_string())?;
                    vec![ns.to_owned()]
                } else {
                    tracked.lock().unwrap_or_else(|e| e.into_inner()).clone()
                };
                let mut count = 0usize;
                let mut before = 0u64;
                let mut after = 0u64;
                for ns in &targets {
                    let stats = backend.compact(ns).map_err(|e| e.to_string())?;
                    count += 1;
                    before = before.saturating_add(stats.bytes_before);
                    after = after.saturating_add(stats.bytes_after);
                }
                Ok((count, before, after))
            }
        }
    }

    pub(crate) fn list_keys(
        &self,
        namespace: Option<&str>,
        prefix: &[u8],
    ) -> Result<Vec<(String, Vec<u8>)>, String> {
        let mut out = Vec::new();
        match self {
            Self::Store {
                namespace: s_ns,
                store,
            } => {
                if namespace.is_some_and(|req| req != s_ns) {
                    return Err(format!(
                        "unknown namespace `{}` (expected `{s_ns}`)",
                        namespace.unwrap_or_default()
                    ));
                }
                let guard = store.lock().unwrap_or_else(|e| e.into_inner());
                for entry in guard.scan_prefix(prefix, MAX_SNAPSHOT_ENTRIES as u32) {
                    out.push((s_ns.clone(), entry.key));
                }
            }
            Self::Manager(mgr) => {
                let guard = mgr.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(ns) = namespace {
                    validate_namespace(ns).map_err(|e| e.to_string())?;
                    if let Some(store) = guard.stores_map().get(ns) {
                        for entry in store.scan_prefix(prefix, MAX_SNAPSHOT_ENTRIES as u32) {
                            out.push((ns.to_owned(), entry.key));
                        }
                    }
                } else {
                    for (ns, store) in guard.stores_map() {
                        let rem = MAX_SNAPSHOT_ENTRIES.saturating_sub(out.len());
                        if rem == 0 {
                            break;
                        }
                        for entry in store.scan_prefix(prefix, rem as u32) {
                            out.push((ns.clone(), entry.key));
                        }
                    }
                }
            }
            Self::Backend {
                backend,
                namespaces: tracked,
            } => {
                let targets = if let Some(ns) = namespace {
                    validate_namespace(ns).map_err(|e| e.to_string())?;
                    self.record_backend_namespace(ns);
                    vec![ns.to_owned()]
                } else {
                    tracked.lock().unwrap_or_else(|e| e.into_inner()).clone()
                };
                for ns in targets {
                    let rem = MAX_SNAPSHOT_ENTRIES.saturating_sub(out.len());
                    if rem == 0 {
                        break;
                    }
                    let entries = backend
                        .scan_prefix(&ns, prefix, rem as u32)
                        .map_err(|e| e.to_string())?;
                    for entry in entries {
                        out.push((ns.clone(), entry.key));
                    }
                }
            }
        }
        Ok(out)
    }
}

impl From<Arc<Mutex<KvStore>>> for StorageDevToolsTarget {
    fn from(store: Arc<Mutex<KvStore>>) -> Self {
        Self::store(DEFAULT_NAMESPACE, store)
    }
}

impl From<Arc<Mutex<KvStoreManager>>> for StorageDevToolsTarget {
    fn from(manager: Arc<Mutex<KvStoreManager>>) -> Self {
        Self::manager(manager)
    }
}

impl From<Arc<dyn StorageBackend>> for StorageDevToolsTarget {
    fn from(backend: Arc<dyn StorageBackend>) -> Self {
        Self::Backend {
            backend,
            namespaces: Arc::new(Mutex::new(vec![DEFAULT_NAMESPACE.to_owned()])),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NamespaceSummary {
    pub(crate) name: String,
    pub(crate) key_count: usize,
    pub(crate) payload_bytes: u64,
    pub(crate) wal_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StorageRowSnapshot {
    pub(crate) namespace: String,
    pub(crate) raw_key: Vec<u8>,
    pub(crate) key_display: String,
    pub(crate) key_is_utf8: bool,
    pub(crate) key_bytes: usize,
    pub(crate) value_preview: String,
    pub(crate) value_bytes: usize,
    pub(crate) value_is_utf8: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StorageSnapshot {
    pub(crate) namespaces: Vec<NamespaceSummary>,
    pub(crate) total_keys: usize,
    pub(crate) total_bytes: u64,
    pub(crate) total_wal_bytes: Option<u64>,
    pub(crate) entries: Vec<StorageRowSnapshot>,
}

fn inspect_kv_store(
    namespace: &str,
    store: &KvStore,
    namespace_filter: Option<&str>,
    max_rows: usize,
) -> (NamespaceSummary, Vec<StorageRowSnapshot>) {
    let entries = store.entries_map();
    let payload_bytes: u64 = entries
        .iter()
        .map(|(k, v)| (k.len() + v.len()) as u64)
        .sum();
    let summary = NamespaceSummary {
        name: namespace.to_owned(),
        key_count: entries.len(),
        payload_bytes,
        wal_bytes: Some(store.log_bytes()),
    };
    let mut rows = Vec::new();
    if namespace_filter.is_none_or(|f| f == namespace) {
        for (k, v) in entries.iter().take(max_rows) {
            rows.push(build_row(namespace, k, v));
        }
    }
    (summary, rows)
}

fn build_row(namespace: &str, key: &[u8], value: &[u8]) -> StorageRowSnapshot {
    let (key_display, key_is_utf8) = format_bytes_preview(key, 64);
    let (value_preview, value_is_utf8) = format_bytes_preview(value, MAX_PREVIEW_CHARS);
    StorageRowSnapshot {
        namespace: namespace.to_owned(),
        raw_key: key.to_vec(),
        key_display,
        key_is_utf8,
        key_bytes: key.len(),
        value_preview,
        value_bytes: value.len(),
        value_is_utf8,
    }
}

pub(crate) fn format_bytes_preview(bytes: &[u8], max_chars: usize) -> (String, bool) {
    if bytes.is_empty() {
        return (String::new(), true);
    }
    if let Ok(text) = core::str::from_utf8(bytes)
        && text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
    {
        let mut out = String::new();
        for (count, ch) in text.chars().enumerate() {
            if count >= max_chars {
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
        return (out, true);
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
    (hex, false)
}

pub(crate) fn format_byte_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}
