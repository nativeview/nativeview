//! Snapshot types, row builders, and byte/size preview formatters for Storage DevTools.

use crate::KvStore;

pub(crate) const MAX_PREVIEW_CHARS: usize = 96;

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

pub(crate) fn inspect_kv_store(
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

pub(crate) fn build_row(namespace: &str, key: &[u8], value: &[u8]) -> StorageRowSnapshot {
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
    nativeview_abi::format_bytes_preview(bytes, max_chars)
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
