//! Pure key presets, binary counter codecs, and live snapshot models for the Storage showcase.

use std::sync::Arc;

use nativeview_storage::{StorageBackend, StorageError, StorageWriteOp};

/// Namespace scoped to the standalone Storage showcase.
pub const STORAGE_NAMESPACE: &str = "showcase_kv";

/// Key for the string theme preference preset.
pub const KEY_THEME_PREF: &str = "theme_pref";
/// Key for the UTF-8 draft note preset.
pub const KEY_DRAFT_NOTE: &str = "draft_note";
/// Key for the 4-byte little-endian `u32` binary counter preset.
pub const KEY_COUNTER_BYTES: &str = "counter_bytes";

/// Selectable values cycled by the `Save theme_pref` button.
pub const THEME_PREF_CYCLE: [&str; 3] = ["dark-ocean", "light-sand", "high-contrast"];

/// Selectable values cycled by the `Save draft_note` button.
pub const DRAFT_NOTE_CYCLE: [&str; 3] = [
    "WAL checkpoint #1",
    "Offline draft #2 — café 🚀",
    "Release checklist #3",
];

/// Crate-unique enum identifying which preset key is focused in the inspector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageShowcaseKey {
    ThemePref,
    DraftNote,
    CounterBytes,
}

impl StorageShowcaseKey {
    /// All three preset keys in display order.
    pub const ALL: [Self; 3] = [Self::ThemePref, Self::DraftNote, Self::CounterBytes];

    /// Storage key string (`theme_pref`, `draft_note`, or `counter_bytes`).
    #[must_use]
    pub const fn key_name(self) -> &'static str {
        match self {
            Self::ThemePref => KEY_THEME_PREF,
            Self::DraftNote => KEY_DRAFT_NOTE,
            Self::CounterBytes => KEY_COUNTER_BYTES,
        }
    }

    /// Button `test_id` selecting this key for inspection / deletion.
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::ThemePref => "inspect-theme-pref",
            Self::DraftNote => "inspect-draft-note",
            Self::CounterBytes => "inspect-counter-bytes",
        }
    }
}

/// Typed reactive-context handle injecting a [`StorageBackend`] into [`crate::app::StorageShowcaseApp`].
#[derive(Clone)]
pub struct StorageBackendHandle {
    backend: Arc<dyn StorageBackend>,
}

impl StorageBackendHandle {
    /// Wraps any [`StorageBackend`] (`NativeStorage`, `BrowserStorage`, or `MemoryStorage`).
    #[must_use]
    pub fn new(backend: Arc<dyn StorageBackend>) -> Self {
        Self { backend }
    }

    /// Borrows the underlying [`StorageBackend`].
    #[must_use]
    pub fn backend(&self) -> &dyn StorageBackend {
        self.backend.as_ref()
    }

    /// Clones the shared [`Arc<dyn StorageBackend>`].
    #[must_use]
    pub fn arc(&self) -> Arc<dyn StorageBackend> {
        Arc::clone(&self.backend)
    }
}

/// Encodes a `u32` counter as 4 little-endian bytes for binary KV storage.
#[must_use]
pub const fn encode_counter_bytes(count: u32) -> [u8; 4] {
    count.to_le_bytes()
}

/// Decodes a 4-byte little-endian `u32` binary counter value.
#[must_use]
pub fn decode_counter_bytes(raw: &[u8]) -> Option<u32> {
    if raw.len() != 4 {
        return None;
    }
    nativeview_codec::ByteReader::new(raw).read_u32().ok()
}

/// Formats binary bytes as uppercase space-separated hex (e.g. `01 00 00 00`).
#[must_use]
pub fn format_hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(3));
    for (idx, b) in bytes.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02X}");
    }
    out
}

/// Live UI readout model hydrated directly from [`StorageBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageSnapshot {
    pub key_count: usize,
    pub keys: Vec<String>,
    pub theme_pref: Option<String>,
    pub draft_note: Option<String>,
    pub counter_raw: Option<Vec<u8>>,
    pub last_op: String,
    pub status_line: String,
    pub has_error: bool,
}

impl StorageSnapshot {
    /// Decoded `u32` counter value (or `0` when `counter_bytes` is absent).
    #[must_use]
    pub fn counter_value(&self) -> u32 {
        self.counter_raw
            .as_deref()
            .and_then(decode_counter_bytes)
            .unwrap_or(0)
    }

    /// Human-readable description of the currently selected preset key and its byte size.
    #[must_use]
    pub fn inspected_summary(&self, selected: StorageShowcaseKey) -> (String, String) {
        let name = selected.key_name();
        match selected {
            StorageShowcaseKey::ThemePref => match self.theme_pref.as_deref() {
                Some(v) => (format!("Selected: {name} ({} bytes)", v.len()), v.to_owned()),
                None => (format!("Selected: {name} (0 bytes)"), "(absent)".to_owned()),
            },
            StorageShowcaseKey::DraftNote => match self.draft_note.as_deref() {
                Some(v) => (format!("Selected: {name} ({} bytes)", v.len()), v.to_owned()),
                None => (format!("Selected: {name} (0 bytes)"), "(absent)".to_owned()),
            },
            StorageShowcaseKey::CounterBytes => match self.counter_raw.as_deref() {
                Some(raw) => {
                    let num = decode_counter_bytes(raw).unwrap_or(0);
                    (
                        format!("Selected: {name} ({} bytes)", raw.len()),
                        format!("{num} [{}]", format_hex_bytes(raw)),
                    )
                }
                None => (format!("Selected: {name} (0 bytes)"), "(absent)".to_owned()),
            },
        }
    }
}

/// Reads the live state of [`STORAGE_NAMESPACE`] directly from `backend` in a single
/// `scan_prefix` pass (zero redundant `get` calls and zero swallowed errors).
pub fn load_storage_snapshot(
    backend: &dyn StorageBackend,
    op_label: &str,
    status_override: Option<String>,
) -> StorageSnapshot {
    if let Err(err) = backend.open(STORAGE_NAMESPACE) {
        return snapshot_error(op_label, &err);
    }
    let entries = match backend.scan_prefix(STORAGE_NAMESPACE, b"", 256) {
        Ok(list) => list,
        Err(err) => return snapshot_error(op_label, &err),
    };
    let mut keys: Vec<String> = Vec::with_capacity(entries.len());
    let mut theme_pref: Option<String> = None;
    let mut draft_note: Option<String> = None;
    let mut counter_raw: Option<Vec<u8>> = None;

    for entry in entries {
        match entry.key.as_slice() {
            k if k == KEY_THEME_PREF.as_bytes() => {
                theme_pref = Some(String::from_utf8_lossy(&entry.value).into_owned());
            }
            k if k == KEY_DRAFT_NOTE.as_bytes() => {
                draft_note = Some(String::from_utf8_lossy(&entry.value).into_owned());
            }
            k if k == KEY_COUNTER_BYTES.as_bytes() => {
                counter_raw = Some(entry.value);
            }
            _ => {}
        }
        keys.push(String::from_utf8_lossy(&entry.key).into_owned());
    }
    keys.sort();

    StorageSnapshot {
        key_count: keys.len(),
        keys,
        theme_pref,
        draft_note,
        counter_raw,
        last_op: op_label.to_owned(),
        status_line: status_override.unwrap_or_else(|| "Status: OK".to_owned()),
        has_error: false,
    }
}

/// Atomically deletes every key in [`STORAGE_NAMESPACE`] by looping `scan_prefix` + `commit_batch`
/// until the namespace is completely empty (no silent 256-key cap).
pub fn clear_storage_namespace(backend: &dyn StorageBackend) -> Result<usize, StorageError> {
    let mut total_deleted = 0usize;
    loop {
        let entries = backend.scan_prefix(STORAGE_NAMESPACE, b"", 256)?;
        if entries.is_empty() {
            break;
        }
        let batch_len = entries.len();
        let ops: Vec<StorageWriteOp> = entries
            .into_iter()
            .map(|e| StorageWriteOp::Delete { key: e.key })
            .collect();
        backend.commit_batch(STORAGE_NAMESPACE, &ops)?;
        total_deleted = total_deleted.saturating_add(batch_len);
    }
    Ok(total_deleted)
}

fn snapshot_error(op_label: &str, err: &StorageError) -> StorageSnapshot {
    StorageSnapshot {
        key_count: 0,
        keys: Vec::new(),
        theme_pref: None,
        draft_note: None,
        counter_raw: None,
        last_op: op_label.to_owned(),
        status_line: format!("Status: {err}"),
        has_error: true,
    }
}
