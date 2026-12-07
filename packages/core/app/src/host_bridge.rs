//! Reactive embedding-host bridge primitives provided in [`ScopeId::ROOT`] by
//! [`crate::ReactiveRuntimeApp`] and [`crate::ReactiveSurfaceApp`]:
//! - [`HostProps`]: canonical single-buffer `NvBinValue` map snapshot under one `RwLock` +
//!   reactive [`Trigger`] (zero intermediate `NvValueTree` allocation on reads and binary updates).
//! - [`HostEventEmitter`]: outbound [`EventBatchBuf`] queue drained by embedding hosts.
//! - [`HostCommands`]: bounded FIFO queue of surface-level `nv.custom` commands (`NodeId::NULL`).

use core::marker::PhantomData;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use nativeview_abi::hybrid::HybridCodec;
use nativeview_abi::{
    encode_bin_value, BinValueView, BinWriter, DecodeError, EventBatchBuf, NodeId, NvPropsRef,
    NvValueTag, NvValueTree, SurfaceId, TimestampUs, EMPTY_BIN_MAP,
};
use nativeview_reactive::{try_use_context, ScopeId, Trigger};

/// Upper bound on queued unhandled host commands before oldest entries are evicted.
pub const MAX_QUEUED_COMMANDS: usize = 256;

/// Reactive embedding-host props snapshot provided in [`ScopeId::ROOT`].
///
/// Stores a single canonical `NvBinValue` map buffer under one `RwLock` paired with a
/// [`nativeview_reactive::Trigger`]. Prop lookups (`get_*`, `decode_prop`, `decode_bin`) read
/// zero-copy directly from the binary map without constructing an intermediate `NvValueTree`,
/// and binary prop updates diff byte-for-byte in place.
///
/// Strictly `!Send + !Sync` because its reactive [`Trigger`] belongs to the owning surface's
/// thread-local [`nativeview_reactive::ReactiveRuntime`].
#[derive(Clone)]
pub struct HostProps {
    raw_map: Arc<RwLock<Vec<u8>>>,
    revision: Arc<AtomicU64>,
    rev_trigger: Option<Trigger>,
    _not_send_sync: PhantomData<*const ()>,
}

impl Default for HostProps {
    fn default() -> Self {
        Self::new_detached()
    }
}

impl HostProps {
    /// Creates a detached non-reactive [`HostProps`] snapshot (safe fallback outside a surface).
    #[must_use]
    pub fn new_detached() -> Self {
        let raw_map = Arc::new(RwLock::new(Vec::new()));
        // Prime OS rwlock state eagerly so steady-state reads perform 0 heap allocations.
        drop(raw_map.read());
        Self {
            raw_map,
            revision: Arc::new(AtomicU64::new(0)),
            rev_trigger: None,
            _not_send_sync: PhantomData,
        }
    }

    /// Creates a reactive [`HostProps`] anchored to `owner_scope` (typically [`ScopeId::ROOT`]).
    #[must_use]
    pub(crate) fn new_reactive(owner_scope: ScopeId) -> Self {
        let raw_map = Arc::new(RwLock::new(Vec::new()));
        drop(raw_map.read());
        Self {
            raw_map,
            revision: Arc::new(AtomicU64::new(0)),
            rev_trigger: Some(Trigger::new_in_scope(owner_scope)),
            _not_send_sync: PhantomData,
        }
    }

    #[track_caller]
    #[inline]
    fn track(&self) {
        if let Some(trig) = self.rev_trigger {
            trig.track();
        }
    }

    #[inline]
    fn read_map_untracked<R>(
        &self,
        f: impl FnOnce(BinValueView<'_>) -> Result<R, DecodeError>,
    ) -> Result<R, DecodeError> {
        let guard = self.raw_map.read().unwrap_or_else(PoisonError::into_inner);
        let bytes = if guard.is_empty() {
            &EMPTY_BIN_MAP[..]
        } else {
            guard.as_slice()
        };
        // `raw_map` only ever stores bytes validated by `BinValueView::parse` or emitted by
        // `BinWriter`, and `EMPTY_BIN_MAP` is canonical — skip redundant O(N) re-validation.
        f(BinValueView::from_validated(bytes))
    }

    #[track_caller]
    #[inline]
    fn read_map<R>(
        &self,
        f: impl FnOnce(BinValueView<'_>) -> Result<R, DecodeError>,
    ) -> Result<R, DecodeError> {
        self.track();
        self.read_map_untracked(f)
    }

    fn apply_canonical_map(&self, next: &[u8]) -> bool {
        let normalized = if next == EMPTY_BIN_MAP { &[] } else { next };
        let changed = {
            let mut guard = self.raw_map.write().unwrap_or_else(PoisonError::into_inner);
            if guard.as_slice() == normalized {
                false
            } else {
                guard.clear();
                guard.extend_from_slice(normalized);
                self.revision.fetch_add(1, Ordering::Release);
                true
            }
        };
        if changed && let Some(trig) = self.rev_trigger {
            trig.notify();
        }
        changed
    }

    /// Returns the monotonic props revision, subscribing the active observer.
    #[track_caller]
    #[inline]
    pub fn revision(&self) -> u64 {
        self.track();
        self.revision.load(Ordering::Acquire)
    }

    /// Returns the monotonic props revision without subscribing.
    #[inline]
    pub fn peek_revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Returns `true` when no props are currently set.
    #[track_caller]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of top-level entries in the props map.
    #[track_caller]
    #[inline]
    pub fn len(&self) -> usize {
        self.read_map(|view| Ok(view.map_len().unwrap_or(0)))
            .unwrap_or(0)
    }

    /// Borrows the `BinValueView` for `key` directly from the single canonical buffer (0 allocs).
    #[track_caller]
    #[inline]
    pub fn get_with<R>(&self, key: &str, f: impl FnOnce(BinValueView<'_>) -> R) -> Option<R> {
        self.read_map(|map| Ok(map.map_get(key).map(f)))
            .ok()
            .flatten()
    }

    /// Borrows the `BinValueView` for `key` without subscribing the active observer.
    #[inline]
    pub fn peek_with<R>(&self, key: &str, f: impl FnOnce(BinValueView<'_>) -> R) -> Option<R> {
        self.read_map_untracked(|map| Ok(map.map_get(key).map(f)))
            .ok()
            .flatten()
    }

    /// Borrows a string prop zero-copy directly from the props buffer (0 heap allocations).
    #[track_caller]
    #[inline]
    pub fn get_str_with<R>(&self, key: &str, f: impl FnOnce(&str) -> R) -> Option<R> {
        self.get_with(key, |v| v.as_str().map(f)).flatten()
    }

    /// Borrows a byte-slice prop zero-copy directly from the props buffer (0 heap allocations).
    #[track_caller]
    #[inline]
    pub fn get_bytes_with<R>(&self, key: &str, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        self.get_with(key, |v| v.as_bytes().map(f)).flatten()
    }

    /// Reads a UTF-8 string prop as an owned `String`, subscribing the active observer.
    #[track_caller]
    #[inline]
    pub fn get_str(&self, key: &str) -> Option<String> {
        self.get_str_with(key, str::to_owned)
    }

    /// Reads a signed 64-bit integer prop, subscribing the active observer.
    #[track_caller]
    #[inline]
    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.get_with(key, |v| v.as_i64()).flatten()
    }

    /// Reads a 64-bit floating-point prop, subscribing the active observer.
    #[track_caller]
    #[inline]
    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get_with(key, |v| v.as_f64()).flatten()
    }

    /// Reads a boolean prop, subscribing the active observer.
    #[track_caller]
    #[inline]
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get_with(key, |v| v.as_bool()).flatten()
    }

    /// Decodes a named prop using its [`HybridCodec`] implementation, subscribing the active observer.
    #[track_caller]
    #[inline]
    pub fn get_hybrid<T: HybridCodec>(&self, key: &str) -> Option<T> {
        self.get_with(key, |v| T::decode_bin(v).ok()).flatten()
    }

    /// Decodes a single named prop via a typed zero-copy `BinValueView` decoder.
    #[track_caller]
    #[inline]
    pub fn decode_prop<P>(
        &self,
        key: &str,
        decode: impl FnOnce(BinValueView<'_>) -> Result<P, DecodeError>,
    ) -> Option<Result<P, DecodeError>> {
        self.get_with(key, decode)
    }

    /// Zero-copy decodes the full props map directly from the stored `NvBinValue` bytes
    /// (zero intermediate `NvValueTree` allocation).
    #[track_caller]
    #[inline]
    pub fn decode_bin<P>(
        &self,
        decode: impl FnOnce(BinValueView<'_>) -> Result<P, DecodeError>,
    ) -> Result<P, DecodeError> {
        self.read_map(decode)
    }

    /// Decodes the props map via an `NvPropsRef`-based decoder (for callers using
    /// `Props::decode_props`). Prefer [`Self::decode_bin`] or [`Self::decode_prop`] on hot
    /// paths to avoid temporary `NvValueTree` construction.
    #[track_caller]
    pub fn decode_view_props<P>(
        &self,
        decode: impl FnOnce(NvPropsRef<'_>) -> Result<P, DecodeError>,
    ) -> Result<P, DecodeError> {
        self.read_map(|view| {
            if view.map_len().unwrap_or(0) == 0 {
                return decode(NvPropsRef::EMPTY);
            }
            let tree = NvValueTree::new(view);
            decode(tree.as_value_ref().as_map().unwrap_or(NvPropsRef::EMPTY))
        })
    }

    /// Replaces the stored props snapshot directly from validated binary `NvBinValue` map bytes.
    /// Rejects non-map values with [`DecodeError::UnexpectedTag`]; empty slices clear to empty.
    pub(crate) fn replace_from_binary(&self, raw: &[u8]) -> Result<bool, DecodeError> {
        if raw.is_empty() {
            return Ok(self.apply_canonical_map(&[]));
        }
        let parsed = BinValueView::parse(raw)?;
        if parsed.tag() != NvValueTag::Map {
            return Err(DecodeError::UnexpectedTag {
                expected: NvValueTag::Map,
                found: parsed.tag() as u32,
            });
        }
        Ok(self.apply_canonical_map(raw))
    }

    /// Encodes `props` once into canonical `NvBinValue` map bytes and swaps if changed.
    pub(crate) fn replace_from_props(&self, props: NvPropsRef<'_>) -> bool {
        if props.is_empty() {
            return self.apply_canonical_map(&[]);
        }
        let mut writer = BinWriter::with_capacity(64);
        writer.map(|m| {
            for (k, v) in props.iter() {
                encode_bin_value(v, m.key(k));
            }
        });
        let Ok(encoded) = writer.finish() else {
            return false;
        };
        self.apply_canonical_map(&encoded)
    }
}

/// Outbound component event queue provided in [`ScopeId::ROOT`] by
/// [`crate::ReactiveRuntimeApp`] and [`crate::ReactiveSurfaceApp`], drained by embedding hosts
/// via `RuntimeApp::drain_emitted_events` / `NvApp::drain_emitted_events`.
#[derive(Clone, Default)]
pub struct HostEventEmitter {
    surface_id: SurfaceId,
    buf: Arc<Mutex<EventBatchBuf>>,
}

impl HostEventEmitter {
    /// Creates an empty outbound event emitter bound to `surface_id`.
    #[must_use]
    pub fn new(surface_id: SurfaceId) -> Self {
        let buf = Arc::new(Mutex::new(EventBatchBuf::new()));
        drop(buf.lock());
        Self { surface_id, buf }
    }

    /// Returns the [`SurfaceId`] stamped onto emitted events.
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Appends a custom named outbound event for the embedding host.
    pub fn emit_custom(&self, node: NodeId, name: &str, data: &[u8]) {
        let mut guard = self.buf.lock().unwrap_or_else(PoisonError::into_inner);
        guard.push_custom(self.surface_id, node, TimestampUs(0), name, data);
    }

    /// Runs `f` directly against the underlying outbound [`EventBatchBuf`].
    pub fn with_batch(&self, f: impl FnOnce(&mut EventBatchBuf)) {
        let mut guard = self.buf.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut guard);
    }

    /// Returns `true` if no outbound events are queued.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }

    /// Returns the number of queued outbound events awaiting host drain.
    #[inline]
    pub fn len(&self) -> usize {
        self.buf
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    pub(crate) fn drain_into(&self, dst: &mut EventBatchBuf) {
        dst.clear();
        let mut guard = self.buf.lock().unwrap_or_else(PoisonError::into_inner);
        core::mem::swap(&mut *guard, dst);
    }
}

type CommandQueue = Arc<Mutex<VecDeque<(String, Vec<u8>)>>>;

/// Bounded reactive FIFO queue of host-dispatched imperative component commands (surface-level
/// `nv.custom` events targeting [`NodeId::NULL`]), provided in [`ScopeId::ROOT`].
///
/// Strictly `!Send + !Sync` because its reactive [`Trigger`] belongs to the owning surface's
/// thread-local [`nativeview_reactive::ReactiveRuntime`].
#[derive(Clone)]
pub struct HostCommands {
    queue: CommandQueue,
    revision: Arc<AtomicU64>,
    rev_trigger: Option<Trigger>,
    _not_send_sync: PhantomData<*const ()>,
}

impl Default for HostCommands {
    fn default() -> Self {
        Self::new_detached()
    }
}

impl HostCommands {
    /// Creates an empty detached command queue with no reactive trigger attached.
    #[must_use]
    pub fn new_detached() -> Self {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        drop(queue.lock());
        Self {
            queue,
            revision: Arc::new(AtomicU64::new(0)),
            rev_trigger: None,
            _not_send_sync: PhantomData,
        }
    }

    #[must_use]
    pub(crate) fn new_reactive(owner_scope: ScopeId) -> Self {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        drop(queue.lock());
        Self {
            queue,
            revision: Arc::new(AtomicU64::new(0)),
            rev_trigger: Some(Trigger::new_in_scope(owner_scope)),
            _not_send_sync: PhantomData,
        }
    }

    #[track_caller]
    #[inline]
    fn track(&self) {
        if let Some(trig) = self.rev_trigger {
            trig.track();
        }
    }

    /// Monotonic command revision, subscribing the active reactive observer.
    #[track_caller]
    #[inline]
    pub fn revision(&self) -> u64 {
        self.track();
        self.revision.load(Ordering::Acquire)
    }

    /// Returns the number of queued commands, subscribing the active observer.
    #[track_caller]
    #[inline]
    pub fn len(&self) -> usize {
        self.track();
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Returns `true` if no host commands are queued, subscribing the active observer.
    #[track_caller]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn push(&self, name: &str, payload: &[u8]) {
        {
            let mut guard = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.len() >= MAX_QUEUED_COMMANDS {
                guard.pop_front();
            }
            guard.push_back((name.to_owned(), payload.to_vec()));
        }
        self.revision.fetch_add(1, Ordering::Release);
        if let Some(trig) = self.rev_trigger {
            trig.notify();
        }
    }

    /// Drains all pending host-dispatched commands in FIFO order and subscribes the active
    /// observer to future command arrivals.
    #[track_caller]
    pub fn drain(&self) -> Vec<(String, Vec<u8>)> {
        self.track();
        let mut guard = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        guard.drain(..).collect()
    }

    /// Drains all pending commands in FIFO order into `f` without allocating a return `Vec`.
    #[track_caller]
    pub fn drain_with(&self, mut f: impl FnMut(&str, &[u8])) {
        self.track();
        loop {
            let next = {
                let mut guard = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
                guard.pop_front()
            };
            let Some((name, payload)) = next else {
                break;
            };
            f(&name, &payload);
        }
    }
}

/// Returns the surface's root [`HostProps`], or `None` outside a [`crate::ReactiveRuntimeApp`].
#[inline]
pub fn try_use_host_props() -> Option<HostProps> {
    try_use_context::<HostProps>()
}

/// Returns the surface's live [`HostProps`], falling back to a detached empty snapshot outside a
/// [`crate::ReactiveRuntimeApp`].
#[inline]
pub fn use_host_props() -> HostProps {
    try_use_context::<HostProps>().unwrap_or_default()
}

/// Returns the surface's root [`HostEventEmitter`], or `None` outside a
/// [`crate::ReactiveRuntimeApp`].
#[inline]
pub fn try_use_host_events() -> Option<HostEventEmitter> {
    try_use_context::<HostEventEmitter>()
}

/// Returns the surface's live [`HostEventEmitter`], falling back to a detached emitter outside a
/// [`crate::ReactiveRuntimeApp`].
#[inline]
pub fn use_host_events() -> HostEventEmitter {
    try_use_context::<HostEventEmitter>().unwrap_or_default()
}

/// Returns the surface's root [`HostCommands`], or `None` outside a
/// [`crate::ReactiveRuntimeApp`].
#[inline]
pub fn try_use_host_commands() -> Option<HostCommands> {
    try_use_context::<HostCommands>()
}

/// Returns the surface's live [`HostCommands`], falling back to a detached queue outside a
/// [`crate::ReactiveRuntimeApp`].
#[inline]
pub fn use_host_commands() -> HostCommands {
    try_use_context::<HostCommands>().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_props_binary_validation_diff_and_clear() {
        let props = HostProps::default();
        assert!(props.is_empty());
        assert_eq!(props.revision(), 0);

        let mut bad = BinWriter::new();
        bad.i64(42);
        let bad_bytes = bad.finish().expect("encode i64");
        assert!(matches!(
            props.replace_from_binary(&bad_bytes),
            Err(DecodeError::UnexpectedTag {
                expected: NvValueTag::Map,
                ..
            })
        ));

        let mut w = BinWriter::new();
        w.map(|m| {
            m.key("title").str("NativeView");
            m.key("count").i64(9);
            m.key("ratio").f64(0.5);
            m.key("enabled").bool(true);
        });
        let map_bytes = w.finish().expect("encode map");
        assert!(props.replace_from_binary(&map_bytes).expect("apply map"));
        assert!(!props.replace_from_binary(&map_bytes).expect("dedup map"));
        assert_eq!(props.revision(), 1);
        assert_eq!(props.len(), 4);
        assert_eq!(props.get_str("title").as_deref(), Some("NativeView"));
        assert_eq!(props.get_i64("count"), Some(9));
        assert_eq!(props.get_f64("ratio"), Some(0.5));
        assert_eq!(props.get_bool("enabled"), Some(true));
        assert_eq!(
            props
                .decode_prop("count", |v| v.as_i64().ok_or(DecodeError::InvalidUtf8))
                .transpose()
                .expect("decode_prop"),
            Some(9)
        );

        assert!(props.replace_from_binary(&[]).expect("clear"));
        assert!(!props.replace_from_binary(&[]).expect("already empty"));
        assert!(props.is_empty());
        assert_eq!(props.revision(), 2);
    }

    #[test]
    fn empty_host_props_decodes_cleanly_and_dedups_canonical_empty_map() {
        let props = HostProps::default();

        // Empty HostProps must decode as a valid 0-entry binary map and empty NvPropsRef.
        let bin_len = props
            .decode_bin(|view| {
                assert_eq!(view.tag(), NvValueTag::Map);
                assert_eq!(view.as_raw_bytes(), &EMPTY_BIN_MAP);
                Ok(view.map_len().expect("map_len"))
            })
            .expect("decode_bin on empty HostProps");
        assert_eq!(bin_len, 0);

        let view_len = props
            .decode_view_props(|p| Ok(p.len()))
            .expect("decode_view_props on empty HostProps");
        assert_eq!(view_len, 0);

        // Passing a BinWriter-encoded empty map to an already-empty HostProps must not bump rev.
        let mut w = BinWriter::new();
        w.map(|_| {});
        let empty_writer_map = w.finish().expect("encode empty map");
        assert_eq!(empty_writer_map.as_slice(), &EMPTY_BIN_MAP);
        assert!(
            !props
                .replace_from_binary(&empty_writer_map)
                .expect("canonical empty map")
        );
        assert_eq!(props.revision(), 0);
        assert!(props.is_empty());

        // Non-empty -> canonical empty map clears and bumps revision once.
        let mut w2 = BinWriter::new();
        w2.map(|m| {
            m.key("k").i64(7);
        });
        assert!(props
            .replace_from_binary(&w2.finish().expect("map"))
            .expect("apply non-empty"));
        assert_eq!(props.revision(), 1);
        assert_eq!(
            props
                .decode_view_props(|p| Ok(p.get("k").and_then(|v| v.as_i64())))
                .expect("decode_view_props non-empty"),
            Some(7)
        );
        assert!(props
            .replace_from_binary(&empty_writer_map)
            .expect("clear with canonical empty map"));
        assert_eq!(props.revision(), 2);
        assert!(!props
            .replace_from_binary(&empty_writer_map)
            .expect("second canonical empty map is no-op"));
        assert_eq!(props.revision(), 2);
    }

    #[test]
    fn host_commands_queue_is_bounded_fifo() {
        let cmds = HostCommands::default();
        for i in 0..(MAX_QUEUED_COMMANDS + 12) {
            cmds.push(&format!("cmd_{i}"), &[i as u8]);
        }
        let drained = cmds.drain();
        assert_eq!(drained.len(), MAX_QUEUED_COMMANDS);
        assert_eq!(drained[0].0, "cmd_12");
        assert_eq!(
            drained[MAX_QUEUED_COMMANDS - 1].0,
            format!("cmd_{}", MAX_QUEUED_COMMANDS + 11)
        );
    }
}
