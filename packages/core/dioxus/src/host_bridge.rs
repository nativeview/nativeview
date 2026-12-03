//! Reactive embedding-host bridge primitives provided in `ScopeId::ROOT` by
//! [`crate::DioxusRuntimeApp`] and [`crate::DioxusSurfaceApp`]:
//! - [`HostProps`]: canonical single-buffer `NveBinValue` map snapshot under one `RwLock`.
//! - [`HostEventEmitter`]: outbound `EventBatchBuf` queue drained by embedding hosts.
//! - [`HostCommands`]: bounded FIFO queue of surface-level `nve.custom` commands (`NodeId::NULL`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use dioxus_core::ScopeId;
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nve_abi::{
    BinValueView, BinWriter, DecodeError, EventBatchBuf, NodeId, NvePropsRef, NveValueTag,
    NveValueTree, SurfaceId, TimestampUs, encode_bin_value,
};

/// Canonical 9-byte empty `NveBinValue` map (`tag=Map, payload_len=0, entry_count=0`).
const EMPTY_BIN_MAP: [u8; 9] = [NveValueTag::Map as u8, 0, 0, 0, 0, 0, 0, 0, 0];

/// Upper bound on queued unhandled host commands before oldest entries are evicted.
pub const MAX_QUEUED_COMMANDS: usize = 256;

#[inline]
pub(crate) fn track_rev_signal(rev_signal: Option<Signal<u64>>) {
    if let Some(sig) = rev_signal
        && dioxus_core::Runtime::try_current().is_some()
    {
        let _ = *sig.read();
    }
}

/// Embedding-host props snapshot provided in `ScopeId::ROOT` context by
/// [`crate::DioxusRuntimeApp`] and [`crate::DioxusSurfaceApp`].
///
/// Stores a single canonical `NveBinValue` map buffer under one `RwLock` so prop reads and
/// typed `HybridCodec` / `decode_props_bin` decoding happen zero-copy directly from the wire
/// bytes with byte-equality diffing on updates.
#[derive(Clone, Default)]
pub struct HostProps {
    raw_map: Arc<RwLock<Vec<u8>>>,
    revision: Arc<AtomicU64>,
    rev_signal: Option<Signal<u64>>,
}

impl HostProps {
    pub(crate) fn new_reactive(owner_scope: ScopeId) -> Self {
        Self {
            raw_map: Arc::new(RwLock::new(Vec::new())),
            revision: Arc::new(AtomicU64::new(0)),
            rev_signal: Some(Signal::new_in_scope(0, owner_scope)),
        }
    }

    #[inline]
    fn with_map_view_res<R>(
        &self,
        f: impl FnOnce(BinValueView<'_>) -> Result<R, DecodeError>,
    ) -> Result<R, DecodeError> {
        track_rev_signal(self.rev_signal);
        let guard = self.raw_map.read().unwrap_or_else(|e| e.into_inner());
        let slice = if guard.is_empty() { &EMPTY_BIN_MAP[..] } else { guard.as_slice() };
        f(BinValueView::parse(slice)?)
    }

    fn swap_canonical_bytes(&self, next: &[u8]) -> bool {
        let mut guard = self.raw_map.write().unwrap_or_else(|e| e.into_inner());
        let normalized = if next == EMPTY_BIN_MAP { &[] } else { next };
        if guard.as_slice() == normalized {
            return false;
        }
        guard.clear();
        guard.extend_from_slice(normalized);
        let rev = self.revision.fetch_add(1, Ordering::Release) + 1;
        drop(guard);
        if let Some(mut sig) = self.rev_signal {
            sig.set(rev);
        }
        true
    }

    pub fn revision(&self) -> u64 {
        track_rev_signal(self.rev_signal);
        self.revision.load(Ordering::Acquire)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        self.with_map_view_res(|v| Ok(v.map_len().unwrap_or(0))).unwrap_or(0)
    }

    pub fn get_with<R>(&self, key: &str, f: impl FnOnce(BinValueView<'_>) -> R) -> Option<R> {
        self.with_map_view_res(|map| Ok(map.map_get(key).map(f))).ok().flatten()
    }

    pub fn get_str(&self, key: &str) -> Option<String> {
        self.get_with(key, |v| v.as_str().map(str::to_owned)).flatten()
    }

    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.get_with(key, |v| v.as_i64()).flatten()
    }

    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get_with(key, |v| v.as_f64()).flatten()
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get_with(key, |v| v.as_bool()).flatten()
    }

    pub fn get_hybrid<T: nve_abi::hybrid::HybridCodec>(&self, key: &str) -> Option<T> {
        self.get_with(key, |v| T::decode_bin(v).ok()).flatten()
    }

    /// Zero-copy decodes the full props map directly from the stored `NveBinValue` bytes
    /// (zero intermediate `NveValueTree` allocation).
    pub fn decode_bin<P>(
        &self,
        decode: impl FnOnce(BinValueView<'_>) -> Result<P, DecodeError>,
    ) -> Result<P, DecodeError> {
        self.with_map_view_res(decode)
    }

    /// Decodes the props map via an `NvePropsRef`-based decoder (for callers using
    /// `Props::decode_props`). Prefer [`Self::decode_bin`] with `Props::decode_props_bin`
    /// on hot render paths to avoid temporary `NveValueTree` construction.
    pub fn decode_view_props<P>(
        &self,
        decode: impl FnOnce(NvePropsRef<'_>) -> Result<P, DecodeError>,
    ) -> Result<P, DecodeError> {
        self.with_map_view_res(|view| {
            if view.map_len().unwrap_or(0) == 0 {
                return decode(NvePropsRef::EMPTY);
            }
            let tree = NveValueTree::new(view);
            decode(tree.as_value_ref().as_map().unwrap_or(NvePropsRef::EMPTY))
        })
    }

    /// Replaces the stored props snapshot directly from validated binary `NveBinValue` map bytes.
    /// Rejects non-map values with [`DecodeError::UnexpectedTag`]; empty slices clear to an empty map.
    pub(crate) fn replace_from_binary(&self, raw: &[u8]) -> Result<bool, DecodeError> {
        if raw.is_empty() {
            return Ok(self.swap_canonical_bytes(&[]));
        }
        let view = BinValueView::parse(raw)?;
        if view.tag() != NveValueTag::Map {
            return Err(DecodeError::UnexpectedTag {
                expected: NveValueTag::Map,
                found: view.tag() as u32,
            });
        }
        Ok(self.swap_canonical_bytes(raw))
    }

    /// Encodes `props` once into canonical `NveBinValue` map bytes and swaps if changed.
    pub(crate) fn replace_from_props(&self, props: NvePropsRef<'_>) -> bool {
        if props.is_empty() {
            return self.swap_canonical_bytes(&[]);
        }
        let mut w = BinWriter::with_capacity(64);
        w.map(|m| {
            for (k, v) in props.iter() {
                encode_bin_value(v, m.key(k));
            }
        });
        let Ok(encoded) = w.finish() else {
            return false;
        };
        self.swap_canonical_bytes(&encoded)
    }
}

/// Outbound component event queue provided in `ScopeId::ROOT` context by
/// [`crate::DioxusRuntimeApp`] and [`crate::DioxusSurfaceApp`], drained by embedding hosts via
/// `NveComponentApi::drain_emitted_events` / `NveApp::drain_emitted_events`.
#[derive(Clone, Default)]
pub struct HostEventEmitter {
    surface_id: SurfaceId,
    buf: Arc<Mutex<EventBatchBuf>>,
}

impl HostEventEmitter {
    pub fn new(surface_id: SurfaceId) -> Self {
        Self {
            surface_id,
            buf: Arc::new(Mutex::new(EventBatchBuf::new())),
        }
    }

    /// Appends a custom named outbound event for the embedding host.
    pub fn emit_custom(&self, node: NodeId, name: &str, data: &[u8]) {
        let mut guard = self.buf.lock().unwrap_or_else(|e| e.into_inner());
        guard.push_custom(self.surface_id, node, TimestampUs(0), name, data);
    }

    /// Runs `f` directly against the underlying outbound [`EventBatchBuf`].
    pub fn with_batch(&self, f: impl FnOnce(&mut EventBatchBuf)) {
        let mut guard = self.buf.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard);
    }

    pub(crate) fn drain_into(&self, dst: &mut EventBatchBuf) {
        dst.clear();
        let mut guard = self.buf.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::swap(&mut *guard, dst);
    }
}

type CommandQueue = Arc<Mutex<VecDeque<(String, Vec<u8>)>>>;

/// Bounded reactive queue of host-dispatched imperative component commands (surface-level
/// `nve.custom` events targeting `NodeId::NULL`), provided in `ScopeId::ROOT` by
/// [`crate::DioxusSurfaceApp`].
#[derive(Clone, Default)]
pub struct HostCommands {
    queue: CommandQueue,
    revision: Arc<AtomicU64>,
    rev_signal: Option<Signal<u64>>,
}

impl HostCommands {
    pub(crate) fn new_reactive(owner_scope: ScopeId) -> Self {
        Self {
            queue: Arc::new(Mutex::new(VecDeque::new())),
            revision: Arc::new(AtomicU64::new(0)),
            rev_signal: Some(Signal::new_in_scope(0, owner_scope)),
        }
    }

    pub fn revision(&self) -> u64 {
        track_rev_signal(self.rev_signal);
        self.revision.load(Ordering::Acquire)
    }

    pub(crate) fn push(&self, name: &str, payload: &[u8]) {
        {
            let mut guard = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            if guard.len() >= MAX_QUEUED_COMMANDS {
                guard.pop_front();
            }
            guard.push_back((name.to_owned(), payload.to_vec()));
        }
        let rev = self.revision.fetch_add(1, Ordering::Release) + 1;
        if let Some(mut sig) = self.rev_signal {
            sig.set(rev);
        }
    }

    /// Drains all pending host-dispatched commands in FIFO order and subscribes the active scope
    /// to future command arrivals.
    pub fn drain(&self) -> Vec<(String, Vec<u8>)> {
        track_rev_signal(self.rev_signal);
        let mut guard = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        guard.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_props_binary_validation_diff_and_bounds() {
        let props = HostProps::default();
        assert!(props.is_empty());
        assert_eq!(props.revision(), 0);

        // Non-map value is rejected with UnexpectedTag.
        let mut bad_w = BinWriter::new();
        bad_w.i64(42);
        let bad_bytes = bad_w.finish().expect("encode i64");
        assert!(matches!(
            props.replace_from_binary(&bad_bytes),
            Err(DecodeError::UnexpectedTag { expected: NveValueTag::Map, .. })
        ));

        // Valid map updates once and deduplicates identical bytes.
        let mut w = BinWriter::new();
        w.map(|m| {
            m.key("title").str("Hello");
            m.key("count").i64(7);
        });
        let map_bytes = w.finish().expect("encode map");
        assert!(props.replace_from_binary(&map_bytes).expect("apply map"));
        assert!(!props.replace_from_binary(&map_bytes).expect("dedup map"));
        assert_eq!(props.revision(), 1);
        assert_eq!(props.len(), 2);
        assert_eq!(props.get_str("title").as_deref(), Some("Hello"));
        assert_eq!(props.get_i64("count"), Some(7));

        // Empty slice resets to empty map and bumps revision once.
        assert!(props.replace_from_binary(&[]).expect("clear"));
        assert!(!props.replace_from_binary(&[]).expect("already empty"));
        assert!(props.is_empty());
        assert_eq!(props.revision(), 2);
    }

    #[test]
    fn host_commands_queue_is_bounded_fifo() {
        let cmds = HostCommands::default();
        for i in 0..(MAX_QUEUED_COMMANDS + 10) {
            cmds.push(&format!("cmd_{i}"), &[i as u8]);
        }
        let drained = cmds.drain();
        assert_eq!(drained.len(), MAX_QUEUED_COMMANDS);
        assert_eq!(drained[0].0, "cmd_10");
        assert_eq!(drained[MAX_QUEUED_COMMANDS - 1].0, format!("cmd_{}", MAX_QUEUED_COMMANDS + 9));
    }
}
