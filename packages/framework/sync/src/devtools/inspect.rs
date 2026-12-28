//! Live room/client inspection, bounded op/conflict log recorder, and snapshot types for
//! [`super::sync_devtools_plugin`].

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use nativeview_codec::canonical_f32_bits;
use nativeview_crdt::CrdtValue;

use crate::doc::{SLOT_FLAG_HAS_VALUE, SyncSlotData, SyncSlotKind};
use crate::runtime::{OutboundWakeKind, SyncRoomBackend};
use crate::{
    AuthorityMode, PresenceTable, RejectedOp, RoomHandle, RoomStatus, StateKey, SyncClient,
    SyncDoc, SyncRejectReason,
};

const DEFAULT_MAX_LOG_ENTRIES: usize = 256;
const MAX_PREVIEW_CHARS: usize = 80;

/// Category tag for an entry stored in [`SyncDevToolsLog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncLogKind {
    /// Local or remote CRDT operation note.
    Op,
    /// Conflict, rejection, or optimistic rollback event.
    Conflict,
    /// Explicit flush or anti-entropy digest resync event.
    Flush,
    /// Room connection or lifecycle transition event.
    Lifecycle,
}

impl SyncLogKind {
    /// Short human-readable label for UI badges and structured snapshots.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Op => "Op",
            Self::Conflict => "Conflict",
            Self::Flush => "Flush",
            Self::Lifecycle => "Lifecycle",
        }
    }
}

/// One bounded diagnostic record stored in [`SyncDevToolsLog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncLogEntry {
    /// Monotonic sequence number assigned when recorded.
    pub seq: u64,
    /// Diagnostic event category.
    pub kind: SyncLogKind,
    /// Short event summary.
    pub summary: String,
    /// Additional diagnostic detail.
    pub detail: String,
}

struct LogState {
    entries: VecDeque<SyncLogEntry>,
    key_names: BTreeMap<StateKey, String>,
    next_seq: u64,
    max_entries: usize,
}

/// Shared bounded op/conflict log recorder and optional human-readable [`StateKey`] label map
/// attached to [`super::sync_devtools_plugin_with_log`].
#[derive(Clone)]
pub struct SyncDevToolsLog {
    inner: Arc<Mutex<LogState>>,
}

impl Default for SyncDevToolsLog {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_LOG_ENTRIES)
    }
}

impl SyncDevToolsLog {
    /// Creates a bounded recorder retaining at most `max_entries` recent entries.
    #[must_use]
    pub fn new(max_entries: usize) -> Self {
        let cap = max_entries.max(1);
        Self {
            inner: Arc::new(Mutex::new(LogState {
                entries: VecDeque::with_capacity(cap.min(64)),
                key_names: BTreeMap::new(),
                next_seq: 1,
                max_entries: cap,
            })),
        }
    }

    /// Associates a human-readable display label (e.g. `"doc.title"`) with a hashed [`StateKey`].
    pub fn register_key_name(&self, key: StateKey, label: impl Into<String>) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.key_names.insert(key, label.into());
    }

    /// Appends a diagnostic record with an explicit [`SyncLogKind`].
    pub fn record(&self, kind: SyncLogKind, summary: impl Into<String>, detail: impl Into<String>) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = st.next_seq;
        st.next_seq = st.next_seq.saturating_add(1);
        if st.entries.len() >= st.max_entries {
            st.entries.pop_front();
        }
        st.entries.push_back(SyncLogEntry {
            seq,
            kind,
            summary: summary.into(),
            detail: detail.into(),
        });
    }

    /// Appends an operation record (`SyncLogKind::Op`).
    pub fn record_op(&self, summary: impl Into<String>, detail: impl Into<String>) {
        self.record(SyncLogKind::Op, summary, detail);
    }

    /// Appends a conflict or rollback record (`SyncLogKind::Conflict`).
    pub fn record_conflict(&self, summary: impl Into<String>, detail: impl Into<String>) {
        self.record(SyncLogKind::Conflict, summary, detail);
    }

    /// Clears all recorded entries and returns how many were removed.
    pub fn clear(&self) -> usize {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let n = st.entries.len();
        st.entries.clear();
        n
    }

    /// Returns a cloned snapshot of recorded entries (newest first).
    #[must_use]
    pub fn entries(&self) -> Vec<SyncLogEntry> {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.entries.iter().rev().cloned().collect()
    }

    fn key_label(&self, key: StateKey) -> Option<String> {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.key_names.get(&key).cloned()
    }
}

/// Target room or client handle inspected by [`super::sync_devtools_plugin`].
#[derive(Clone)]
pub enum SyncDevToolsTarget {
    /// Inspects a shared [`RoomHandle`] (client-backed or in-process server/SSR room).
    Room(RoomHandle),
    /// Inspects a shared `Arc<Mutex<SyncClient>>`.
    Client(Arc<Mutex<SyncClient>>),
}

impl From<RoomHandle> for SyncDevToolsTarget {
    fn from(handle: RoomHandle) -> Self {
        Self::Room(handle)
    }
}

impl From<Arc<Mutex<SyncClient>>> for SyncDevToolsTarget {
    fn from(client: Arc<Mutex<SyncClient>>) -> Self {
        Self::Client(client)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeerSnapshot {
    pub(crate) peer_id: u64,
    pub(crate) is_self: bool,
    pub(crate) seq: u32,
    pub(crate) last_seen_ms: u64,
    pub(crate) cursor_bits: Option<(u32, u32)>,
    pub(crate) meta_bytes: usize,
    pub(crate) meta_preview: String,
}

impl PeerSnapshot {
    pub(crate) fn cursor_coords(&self) -> Option<(f32, f32)> {
        self.cursor_bits
            .map(|(xb, yb)| (f32::from_bits(xb), f32::from_bits(yb)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CrdtEntrySnapshot {
    pub(crate) slot_id: u32,
    pub(crate) key_hex: String,
    pub(crate) label: String,
    pub(crate) kind: &'static str,
    pub(crate) data_version: u32,
    pub(crate) dirty: bool,
    pub(crate) has_value: bool,
    pub(crate) subscriber_count: u32,
    pub(crate) value_summary: String,
    pub(crate) item_len: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RejectionSnapshot {
    pub(crate) op_peer: u64,
    pub(crate) op_seq: u64,
    pub(crate) reason: &'static str,
    pub(crate) detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyncSnapshot {
    pub(crate) room_id: String,
    pub(crate) local_peer_id: u64,
    pub(crate) status: &'static str,
    pub(crate) authority_mode: &'static str,
    pub(crate) room_epoch: u32,
    pub(crate) dirty_slots: usize,
    pub(crate) pending_outbox: usize,
    pub(crate) pending_acks: usize,
    pub(crate) peers: Vec<PeerSnapshot>,
    pub(crate) entries: Vec<CrdtEntrySnapshot>,
    pub(crate) rejections: Vec<RejectionSnapshot>,
    pub(crate) log: Vec<SyncLogEntry>,
}

impl SyncDevToolsTarget {
    pub(crate) fn capture_snapshot(&self, log: &SyncDevToolsLog) -> SyncSnapshot {
        match self {
            Self::Room(handle) => handle.0.state.with(|st| {
                let mut peers = Vec::new();
                if st.local_presence.registered {
                    let cursor_bits = st
                        .local_presence
                        .cursor()
                        .map(|(x, y)| (canonical_f32_bits(x), canonical_f32_bits(y)));
                    let meta = st.local_presence.meta_slice();
                    peers.push(PeerSnapshot {
                        peer_id: st.backend.peer_id().as_u64(),
                        is_self: true,
                        seq: 0,
                        last_seen_ms: st.clock.now_ms(),
                        cursor_bits,
                        meta_bytes: meta.len(),
                        meta_preview: format_meta_preview(meta),
                    });
                }
                collect_presence_peers(st.backend.presence(), &mut peers);
                peers.sort_by_key(|p| (!p.is_self, p.peer_id));

                match &st.backend {
                    SyncRoomBackend::Client(c) => snapshot_from_client(c, peers, log),
                    SyncRoomBackend::InProcess(ip) => SyncSnapshot {
                        room_id: ip.room_id.to_string(),
                        local_peer_id: ip.doc.local_peer().as_u64(),
                        status: status_str(ip.status),
                        authority_mode: "InProcess",
                        room_epoch: ip.doc.room_epoch(),
                        dirty_slots: ip.doc.dirty_slots.len(),
                        pending_outbox: ip.host_records.len(),
                        pending_acks: 0,
                        peers,
                        entries: collect_doc_entries(&ip.doc, log),
                        rejections: Vec::new(),
                        log: log.entries(),
                    },
                }
            }),
            Self::Client(client) => {
                let guard = client.lock().unwrap_or_else(|e| e.into_inner());
                let mut peers = Vec::new();
                collect_presence_peers(guard.presence(), &mut peers);
                peers.sort_by_key(|p| p.peer_id);
                snapshot_from_client(&guard, peers, log)
            }
        }
    }

    pub(crate) fn flush_or_resync(&self, log: &SyncDevToolsLog) -> String {
        match self {
            Self::Room(handle) => {
                let (summary, wake_ui, wake_out) =
                    handle.0.state.with(|st| match &mut st.backend {
                        SyncRoomBackend::Client(c) => {
                            let before = c.sync_outbox.len();
                            c.flush_local_deltas();
                            c.enqueue_digest();
                            let after = c.sync_outbox.len();
                            let msg = format!(
                                "Flushed local deltas & queued digest (outbox {before} -> {after})"
                            );
                            (msg, st.ui_cb(), st.outbound_cb())
                        }
                        SyncRoomBackend::InProcess(ip) => {
                            let msg = format!(
                                "In-process room sync check (dirty slots: {}, host records: {})",
                                ip.doc.dirty_slots.len(),
                                ip.host_records.len()
                            );
                            (msg, st.ui_cb(), None)
                        }
                    });
                if let Some(cb) = wake_out {
                    cb(OutboundWakeKind::SyncDelta);
                }
                if let Some(cb) = wake_ui {
                    cb();
                }
                log.record(SyncLogKind::Flush, "Flush / Resync", summary.clone());
                summary
            }
            Self::Client(client) => {
                let msg = {
                    let mut guard = client.lock().unwrap_or_else(|e| e.into_inner());
                    let before = guard.sync_outbox.len();
                    guard.flush_local_deltas();
                    guard.enqueue_digest();
                    let after = guard.sync_outbox.len();
                    format!("Flushed local deltas & queued digest (outbox {before} -> {after})")
                };
                log.record(SyncLogKind::Flush, "Flush / Resync", msg.clone());
                msg
            }
        }
    }

    pub(crate) fn clear_logs(&self, log: &SyncDevToolsLog) -> (usize, usize) {
        let cleared_log = log.clear();
        let cleared_rejections = match self {
            Self::Room(handle) => handle.0.state.with(|st| match &mut st.backend {
                SyncRoomBackend::Client(c) => {
                    let n = c.rejections().len();
                    c.clear_rejections();
                    n
                }
                SyncRoomBackend::InProcess(_) => 0,
            }),
            Self::Client(client) => {
                let mut guard = client.lock().unwrap_or_else(|e| e.into_inner());
                let n = guard.rejections().len();
                guard.clear_rejections();
                n
            }
        };
        (cleared_log, cleared_rejections)
    }
}

fn snapshot_from_client(
    client: &SyncClient,
    peers: Vec<PeerSnapshot>,
    log: &SyncDevToolsLog,
) -> SyncSnapshot {
    let rejections = client.rejections().iter().map(rejection_snapshot).collect();
    SyncSnapshot {
        room_id: client.room_id().to_string(),
        local_peer_id: client.peer_id().as_u64(),
        status: status_str(client.status()),
        authority_mode: authority_str(client.authority_mode()),
        room_epoch: client.room_epoch(),
        dirty_slots: client.doc().dirty_slots.len(),
        pending_outbox: client.sync_outbox.len() + client.pending_records.len(),
        pending_acks: client.pending_ack_count(),
        peers,
        entries: collect_doc_entries(client.doc(), log),
        rejections,
        log: log.entries(),
    }
}

fn collect_presence_peers(table: &PresenceTable, out: &mut Vec<PeerSnapshot>) {
    for (slot, meta) in table.iter_active() {
        let cursor_bits = slot
            .cursor()
            .map(|(x, y)| (canonical_f32_bits(x), canonical_f32_bits(y)));
        out.push(PeerSnapshot {
            peer_id: slot.peer_id.as_u64(),
            is_self: false,
            seq: slot.seq,
            last_seen_ms: slot.last_seen_ms,
            cursor_bits,
            meta_bytes: meta.len(),
            meta_preview: format_meta_preview(meta),
        });
    }
}

fn collect_doc_entries(doc: &SyncDoc, log: &SyncDevToolsLog) -> Vec<CrdtEntrySnapshot> {
    let mut entries = Vec::with_capacity(doc.meta.len());
    for (idx, meta) in doc.meta.iter().enumerate() {
        let has_value = (meta.flags & SLOT_FLAG_HAS_VALUE) != 0;
        let key_hex = meta.state_key.to_string();
        let label = match log.key_label(meta.state_key) {
            Some(name) => format!("{name} ({key_hex})"),
            None => key_hex.clone(),
        };
        let (value_summary, item_len) = match doc.payloads.get(idx).map(|p| &p.data) {
            Some(SyncSlotData::Lww { register, .. }) => {
                if has_value {
                    (format_crdt_value(register.value()), None)
                } else {
                    ("(unset)".to_owned(), None)
                }
            }
            Some(SyncSlotData::RgaList { list }) => {
                let len = list.visible_len();
                let preview: Vec<String> = list
                    .iter_visible()
                    .take(6)
                    .map(|n| format_crdt_value(&n.value))
                    .collect();
                let suffix = if len > 6 { ", ..." } else { "" };
                (
                    format!("len={len} [{}{suffix}]", preview.join(", ")),
                    Some(len),
                )
            }
            Some(SyncSlotData::OrSet { u64_set, str_set }) => {
                let len = u64_set.len() + str_set.len();
                let mut items = Vec::new();
                for v in u64_set.iter().take(6) {
                    items.push(v.to_string());
                }
                for s in str_set.iter().take(6usize.saturating_sub(items.len())) {
                    items.push(format!("\"{s}\""));
                }
                let suffix = if len > 6 { ", ..." } else { "" };
                (
                    format!("len={len} {{{}{suffix}}}", items.join(", ")),
                    Some(len),
                )
            }
            Some(SyncSlotData::PnCounter { counter, peer_ops }) => (
                format!("{} ({} peers)", counter.value(), peer_ops.len()),
                Some(peer_ops.len()),
            ),
            Some(SyncSlotData::GCounter { counter, peer_ops }) => (
                format!("{} ({} peers)", counter.value(), peer_ops.len()),
                Some(peer_ops.len()),
            ),
            Some(SyncSlotData::Text(text)) => {
                let text = text.text();
                let preview: String = text.as_str().chars().take(MAX_PREVIEW_CHARS).collect();
                (format!("{} B {preview:?}", text.len()), Some(text.len()))
            }
            None => ("(missing payload)".to_owned(), None),
        };
        entries.push(CrdtEntrySnapshot {
            slot_id: idx as u32,
            key_hex,
            label,
            kind: slot_kind_str(meta.kind),
            data_version: meta.data_version,
            dirty: meta.is_dirty(),
            has_value,
            subscriber_count: meta.subscriber_count,
            value_summary,
            item_len,
        });
    }
    entries
}

fn rejection_snapshot(rej: &RejectedOp) -> RejectionSnapshot {
    RejectionSnapshot {
        op_peer: rej.ops.id.peer.as_u64(),
        op_seq: rej.ops.id.seq,
        reason: reject_reason_str(rej.reason),
        detail: rej.detail.clone(),
    }
}

fn status_str(status: RoomStatus) -> &'static str {
    match status {
        RoomStatus::Offline => "Offline",
        RoomStatus::Connecting => "Connecting",
        RoomStatus::Syncing => "Syncing",
        RoomStatus::Connected => "Connected",
        RoomStatus::Refused => "Refused",
    }
}

fn authority_str(mode: AuthorityMode) -> &'static str {
    match mode {
        AuthorityMode::CrdtPeer => "CrdtPeer",
        AuthorityMode::ServerValidated => "ServerValidated",
    }
}

fn slot_kind_str(kind: SyncSlotKind) -> &'static str {
    match kind {
        SyncSlotKind::Lww => "lww",
        SyncSlotKind::RgaList => "rga_list",
        SyncSlotKind::OrSet => "or_set",
        SyncSlotKind::PnCounter => "pn_counter",
        SyncSlotKind::GCounter => "g_counter",
        SyncSlotKind::Text => "text",
    }
}

fn reject_reason_str(reason: SyncRejectReason) -> &'static str {
    match reason {
        SyncRejectReason::Unauthorized => "Unauthorized",
        SyncRejectReason::InvalidSchema => "InvalidSchema",
        SyncRejectReason::RoomFull => "RoomFull",
        SyncRejectReason::RateLimited => "RateLimited",
        SyncRejectReason::ConflictRejected => "ConflictRejected",
        SyncRejectReason::ClockDriftExceeded => "ClockDriftExceeded",
        SyncRejectReason::RoomNotFound => "RoomNotFound",
        SyncRejectReason::UnsupportedVersion => "UnsupportedVersion",
        SyncRejectReason::AccessRevoked => "AccessRevoked",
        SyncRejectReason::PeerIdTaken => "PeerIdTaken",
        SyncRejectReason::NotJoined => "NotJoined",
        SyncRejectReason::PeerIdBusy => "PeerIdBusy",
    }
}

fn format_crdt_value(val: &CrdtValue) -> String {
    match val {
        CrdtValue::Unit => "()".to_owned(),
        CrdtValue::Bool(b) => b.to_string(),
        CrdtValue::U32(n) => n.to_string(),
        CrdtValue::U64(n) => n.to_string(),
        CrdtValue::I64(n) => n.to_string(),
        CrdtValue::Utf8(s) => {
            let mut out = String::from("\"");
            for (idx, ch) in s.chars().enumerate() {
                if idx >= MAX_PREVIEW_CHARS {
                    out.push_str("...");
                    break;
                }
                out.push(ch);
            }
            out.push('"');
            out
        }
        CrdtValue::Bytes(b) => format!("bytes({} B)", b.len()),
    }
}

fn format_meta_preview(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "(none)".to_owned();
    }
    if let Ok(text) = core::str::from_utf8(bytes)
        && text.chars().all(|c| !c.is_control())
    {
        let mut out = String::new();
        for (idx, ch) in text.chars().enumerate() {
            if idx >= 48 {
                out.push_str("...");
                break;
            }
            out.push(ch);
        }
        return out;
    }
    let mut hex = String::from("0x");
    for &b in bytes.iter().take(16) {
        use core::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    if bytes.len() > 16 {
        hex.push_str("...");
    }
    hex
}
