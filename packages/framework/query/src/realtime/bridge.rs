//! Concrete, zero-generic [`RealtimeBridge`] connecting any [`RealtimeSource`] to
//! [`QueryClient`] / [`ErasedQueryClient`] and optional [`EntityStore`] with burst tag
//! coalescing, reconnect catch-up, and centralized `401 Unauthorized` propagation.

use nativeview_rpc::{MaybeSend, MaybeSync, Tag64, Transport};

use crate::auth::UnauthorizedSource;
use crate::engine::{CacheLock, QueryClient};
use crate::entity::EntityStore;
use crate::erased::ErasedQueryClient;
use crate::state::WakeCallback;
use crate::types::{Shared, WeakShared};

use super::{
    RealtimeConnectionState, RealtimeDecoder, RealtimeDirective, RealtimeError, RealtimeRawEvent,
    RealtimeSource,
};

#[cfg(not(target_arch = "wasm32"))]
type InvalidateTagsFn = std::sync::Arc<dyn Fn(&[Tag64]) + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type InvalidateTagsFn = std::rc::Rc<dyn Fn(&[Tag64])>;

#[cfg(not(target_arch = "wasm32"))]
type InvalidateAllFn = std::sync::Arc<dyn Fn() + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type InvalidateAllFn = std::rc::Rc<dyn Fn()>;

#[cfg(not(target_arch = "wasm32"))]
type NotifyUnauthFn = std::sync::Arc<dyn Fn(u64) + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type NotifyUnauthFn = std::rc::Rc<dyn Fn(u64)>;

#[cfg(not(target_arch = "wasm32"))]
type NowMsFn = std::sync::Arc<dyn Fn() -> u64 + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type NowMsFn = std::rc::Rc<dyn Fn() -> u64>;

/// Configuration controlling [`RealtimeBridge`] burst coalescing and reconnect catch-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeBridgeConfig {
    /// Burst coalescing window in milliseconds for [`RealtimeDirective::InvalidateTags`]
    /// (`0` flushes immediately on every event; default: `50` ms).
    pub coalesce_ms: u32,
    /// When `true` (default), transitioning `Reconnecting -> Connected` automatically triggers
    /// catch-up invalidation (`resync_tags` if set, otherwise `invalidate_all`).
    pub invalidate_on_reconnect: bool,
    /// Optional narrowed tag list invalidated on reconnect catch-up and
    /// [`RealtimeDirective::Resync`]. When `None`, catch-up triggers wildcard `invalidate_all`.
    pub resync_tags: Option<Vec<Tag64>>,
}

impl Default for RealtimeBridgeConfig {
    #[inline]
    fn default() -> Self {
        Self {
            coalesce_ms: 50,
            invalidate_on_reconnect: true,
            resync_tags: None,
        }
    }
}

impl RealtimeBridgeConfig {
    /// Sets the tag burst coalescing window in milliseconds (`0` = immediate flush).
    #[inline]
    pub const fn with_coalesce_ms(mut self, ms: u32) -> Self {
        self.coalesce_ms = ms;
        self
    }

    /// Enables or disables automatic catch-up invalidation on `Reconnecting -> Connected`.
    #[inline]
    pub const fn with_invalidate_on_reconnect(mut self, enabled: bool) -> Self {
        self.invalidate_on_reconnect = enabled;
        self
    }

    /// Sets explicit catch-up tags instead of wildcard `invalidate_all` on reconnect / `Resync`.
    #[inline]
    pub fn with_resync_tags(mut self, tags: Vec<Tag64>) -> Self {
        self.resync_tags = Some(tags);
        self
    }
}

struct BridgeState {
    conn_state: RealtimeConnectionState,
    last_error: Option<RealtimeError>,
    reconnect_count: u32,
    last_event_id: Option<String>,
    pending_tags: Vec<Tag64>,
    pending_coalesce_since_ms: Option<u64>,
    state_wake_cb: Option<WakeCallback>,
    state_wake_cb_id: u64,
    closed: bool,
}

struct RealtimeBridgeInner {
    invalidate_tags: InvalidateTagsFn,
    invalidate_all: InvalidateAllFn,
    notify_unauthorized: NotifyUnauthFn,
    now_ms: NowMsFn,
    entities: Option<EntityStore>,
    source: Shared<dyn RealtimeSource>,
    decoder: RealtimeDecoder,
    config: RealtimeBridgeConfig,
    attached_clear_epoch: u64,
    state: CacheLock<BridgeState>,
}

impl Drop for RealtimeBridgeInner {
    fn drop(&mut self) {
        let already_closed = self.state.with(|s| {
            let was = s.closed;
            s.closed = true;
            s.conn_state = RealtimeConnectionState::Closed;
            s.pending_tags.clear();
            s.pending_coalesce_since_ms = None;
            was
        });
        if !already_closed {
            self.source.close();
        }
    }
}

/// Cloneable, concrete (non-generic) realtime bridge connecting a [`RealtimeSource`] to a
/// [`QueryClient`] / [`ErasedQueryClient`] and optional [`EntityStore`].
///
/// Callbacks handed to the [`RealtimeSource`] hold only a weak pointer to the bridge so dropping
/// the last [`RealtimeBridge`] handle automatically closes the underlying source with zero
/// reference cycles or thread leaks.
#[derive(Clone)]
pub struct RealtimeBridge {
    inner: Shared<RealtimeBridgeInner>,
}

impl PartialEq for RealtimeBridge {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Shared::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for RealtimeBridge {}

impl core::fmt::Debug for RealtimeBridge {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.inner.state.with(|s| {
            f.debug_struct("RealtimeBridge")
                .field("state", &s.conn_state)
                .field("reconnect_count", &s.reconnect_count)
                .field("pending_tags", &s.pending_tags.len())
                .field("closed", &s.closed)
                .finish()
        })
    }
}

impl RealtimeBridge {
    /// Attaches concrete [`RealtimeSource`] `source` to `client` (and optional `entities`),
    /// immediately starting the stream.
    pub fn attach<T, C, S>(
        client: &QueryClient<T, C>,
        entities: Option<EntityStore>,
        source: Shared<S>,
        decoder: RealtimeDecoder,
        config: RealtimeBridgeConfig,
    ) -> Self
    where
        T: Transport,
        C: Clone + MaybeSend + MaybeSync + 'static,
        S: RealtimeSource,
    {
        let dyn_source: Shared<dyn RealtimeSource> = source;
        Self::attach_dyn(client, entities, dyn_source, decoder, config)
    }

    /// Attaches a type-erased [`RealtimeSource`] to an [`ErasedQueryClient`] (and optional
    /// `entities`), immediately starting the stream.
    pub fn attach_erased(
        client: &ErasedQueryClient,
        entities: Option<EntityStore>,
        source: Shared<dyn RealtimeSource>,
        decoder: RealtimeDecoder,
        config: RealtimeBridgeConfig,
    ) -> Self {
        Self::attach_dyn(client, entities, source, decoder, config)
    }

    fn attach_dyn<T, C>(
        client: &QueryClient<T, C>,
        entities: Option<EntityStore>,
        source: Shared<dyn RealtimeSource>,
        decoder: RealtimeDecoder,
        config: RealtimeBridgeConfig,
    ) -> Self
    where
        T: Transport,
        C: Clone + MaybeSend + MaybeSync + 'static,
    {
        let attached_clear_epoch = client.clear_epoch();
        let weak_tags = Shared::downgrade(&client.inner);
        let invalidate_tags: InvalidateTagsFn = Shared::new(move |tags: &[Tag64]| {
            if let Some(inner) = weak_tags.upgrade() {
                let c = QueryClient { inner };
                let _ = c.invalidate_tags(tags);
            }
        });

        let weak_all = Shared::downgrade(&client.inner);
        let invalidate_all: InvalidateAllFn = Shared::new(move || {
            if let Some(inner) = weak_all.upgrade() {
                let c = QueryClient { inner };
                let _ = c.invalidate_all();
            }
        });

        let weak_unauth = Shared::downgrade(&client.inner);
        let notify_unauthorized: NotifyUnauthFn = Shared::new(move |epoch: u64| {
            if let Some(inner) = weak_unauth.upgrade() {
                let c = QueryClient { inner };
                let _ = c.notify_unauthorized(UnauthorizedSource::Realtime, epoch);
            }
        });

        let weak_clock = Shared::downgrade(&client.inner);
        let now_ms: NowMsFn = Shared::new(move || {
            weak_clock
                .upgrade()
                .map_or(0, |inner| inner.clock.now_ms())
        });

        let inner = Shared::new(RealtimeBridgeInner {
            invalidate_tags,
            invalidate_all,
            notify_unauthorized,
            now_ms,
            entities,
            source: Shared::clone(&source),
            decoder,
            config,
            attached_clear_epoch,
            state: CacheLock::new(BridgeState {
                conn_state: RealtimeConnectionState::Disconnected,
                last_error: None,
                reconnect_count: 0,
                last_event_id: None,
                pending_tags: Vec::new(),
                pending_coalesce_since_ms: None,
                state_wake_cb: None,
                state_wake_cb_id: 0,
                closed: false,
            }),
        });

        let weak_ev: WeakShared<RealtimeBridgeInner> = Shared::downgrade(&inner);
        let on_event = Shared::new(move |raw: RealtimeRawEvent| {
            if let Some(strong) = weak_ev.upgrade() {
                handle_raw_event(&strong, raw);
            }
        });

        let weak_st: WeakShared<RealtimeBridgeInner> = Shared::downgrade(&inner);
        let on_state = Shared::new(move |next: RealtimeConnectionState| {
            if let Some(strong) = weak_st.upgrade() {
                handle_state_change(&strong, next);
            }
        });

        let weak_err: WeakShared<RealtimeBridgeInner> = Shared::downgrade(&inner);
        let on_error = Shared::new(move |err: RealtimeError| {
            if let Some(strong) = weak_err.upgrade() {
                handle_error(&strong, err);
            }
        });

        source.start(on_event, on_state, on_error);

        Self { inner }
    }

    /// Returns the current [`RealtimeConnectionState`] (zero allocations).
    #[inline]
    pub fn state(&self) -> RealtimeConnectionState {
        self.inner.state.with(|s| s.conn_state)
    }

    /// Returns the most recent [`RealtimeError`] observed by the stream, if any.
    pub fn last_error(&self) -> Option<RealtimeError> {
        self.inner.state.with(|s| s.last_error.clone())
    }

    /// Returns how many times this bridge has completed a `Reconnecting -> Connected` recovery
    /// (zero allocations).
    #[inline]
    pub fn reconnect_count(&self) -> u32 {
        self.inner.state.with(|s| s.reconnect_count)
    }

    /// Returns the most recent non-empty server event ID observed by the bridge, if any.
    pub fn last_event_id(&self) -> Option<String> {
        self.inner.state.with(|s| s.last_event_id.clone())
    }

    /// Returns `true` when one or more burst `InvalidateTags` directives are queued awaiting
    /// [`Self::flush_coalesced`] (zero allocations).
    #[inline]
    pub fn has_pending_coalesced(&self) -> bool {
        self.inner.state.with(|s| !s.pending_tags.is_empty())
    }

    /// Returns the configured burst coalescing window in milliseconds (zero allocations).
    #[inline]
    pub fn coalesce_ms(&self) -> u32 {
        self.inner.config.coalesce_ms
    }

    /// Returns the monotonic timestamp (ms) when the current un-flushed coalescing window started,
    /// if any (zero allocations).
    #[inline]
    pub fn pending_coalesce_since_ms(&self) -> Option<u64> {
        self.inner.state.with(|s| s.pending_coalesce_since_ms)
    }

    /// Pauses the underlying [`RealtimeSource`], closing its live socket while preserving
    /// `last_event_id` for [`Self::resume`].
    pub fn pause(&self) {
        let closed = self.inner.state.with(|s| s.closed);
        if !closed {
            self.inner.source.pause();
        }
    }

    /// Resumes a paused [`RealtimeSource`].
    pub fn resume(&self) {
        let closed = self.inner.state.with(|s| s.closed);
        if !closed {
            self.inner.source.resume();
        }
    }

    /// Permanently closes this bridge and its underlying [`RealtimeSource`], dropping any pending
    /// coalesced tags and waking state observers strictly outside the lock.
    pub fn close(&self) {
        let (should_close, wake) = self.inner.state.with(|s| {
            if s.closed {
                return (false, None);
            }
            s.closed = true;
            s.conn_state = RealtimeConnectionState::Closed;
            s.pending_tags.clear();
            s.pending_coalesce_since_ms = None;
            (true, s.state_wake_cb.clone())
        });
        if should_close {
            self.inner.source.close();
            if let Some(cb) = wake {
                cb();
            }
        }
    }

    /// Flushes all coalesced `InvalidateTags` buffered during the current burst window in ONE
    /// cache invalidation call, returning the number of distinct tags flushed.
    pub fn flush_coalesced(&self) -> usize {
        let tags = self.inner.state.with(|s| {
            s.pending_coalesce_since_ms = None;
            core::mem::take(&mut s.pending_tags)
        });
        let count = tags.len();
        if count > 0 {
            (self.inner.invalidate_tags)(&tags);
        }
        count
    }

    /// Registers a wake callback invoked strictly outside the lock whenever connection state,
    /// last error, `last_event_id`, or coalescing timer armed status changes, returning a
    /// monotonic token for [`Self::clear_state_wake_callback`].
    pub fn set_state_wake_callback(&self, cb: WakeCallback) -> u64 {
        self.inner.state.with(|s| {
            s.state_wake_cb_id = s.state_wake_cb_id.wrapping_add(1).max(1);
            s.state_wake_cb = Some(cb);
            s.state_wake_cb_id
        })
    }

    /// Detaches the state wake callback registered under `token`.
    pub fn clear_state_wake_callback(&self, token: u64) {
        self.inner.state.with(|s| {
            if s.state_wake_cb_id == token {
                s.state_wake_cb = None;
            }
        });
    }
}

fn dispatch_resync(inner: &RealtimeBridgeInner) {
    if let Some(ref resync_tags) = inner.config.resync_tags {
        if !resync_tags.is_empty() {
            (inner.invalidate_tags)(resync_tags);
        }
    } else {
        inner.state.with(|s| {
            s.pending_tags.clear();
            s.pending_coalesce_since_ms = None;
        });
        (inner.invalidate_all)();
    }
}

fn handle_state_change(inner: &RealtimeBridgeInner, next: RealtimeConnectionState) {
    let (should_catch_up, wake) = inner.state.with(|s| {
        if s.closed && next != RealtimeConnectionState::Closed {
            return (false, None);
        }
        let prev = s.conn_state;
        if prev == next {
            return (false, None);
        }
        s.conn_state = next;
        let recovered = matches!(prev, RealtimeConnectionState::Reconnecting { .. })
            && next == RealtimeConnectionState::Connected;
        if recovered {
            s.reconnect_count = s.reconnect_count.saturating_add(1);
        }
        if next == RealtimeConnectionState::Connected {
            s.last_error = None;
        }
        let catch_up = recovered && inner.config.invalidate_on_reconnect;
        (catch_up, s.state_wake_cb.clone())
    });
    if should_catch_up {
        dispatch_resync(inner);
    }
    if let Some(cb) = wake {
        cb();
    }
}

fn handle_error(inner: &RealtimeBridgeInner, err: RealtimeError) {
    let is_unauth = matches!(err, RealtimeError::Unauthorized(_));
    let (accepted, wake) = inner.state.with(|s| {
        if s.closed {
            return (false, None);
        }
        s.last_error = Some(err);
        (true, s.state_wake_cb.clone())
    });
    if !accepted {
        return;
    }
    if is_unauth {
        (inner.notify_unauthorized)(inner.attached_clear_epoch);
    }
    if let Some(cb) = wake {
        cb();
    }
}

const MAX_DIRECTIVE_BATCH_DEPTH: usize = 8;
const MAX_DIRECTIVE_BATCH_OPS: usize = 256;

fn handle_raw_event(inner: &RealtimeBridgeInner, raw: RealtimeRawEvent) {
    let (closed, id_wake) = inner.state.with(|s| {
        if s.closed {
            return (true, None);
        }
        let mut id_changed = false;
        if let Some(ref id) = raw.id
            && !id.is_empty()
            && s.last_event_id.as_deref() != Some(id.as_str())
        {
            s.last_event_id = Some(id.clone());
            id_changed = true;
        }
        (false, id_changed.then(|| s.state_wake_cb.clone()).flatten())
    });
    if closed {
        return;
    }
    if let Some(cb) = id_wake {
        cb();
    }

    let initial = (inner.decoder)(&raw);
    let mut stack: Vec<(RealtimeDirective, usize)> = vec![(initial, 0)];
    let mut processed = 0usize;

    while let Some((directive, depth)) = stack.pop() {
        if processed >= MAX_DIRECTIVE_BATCH_OPS {
            break;
        }
        processed += 1;
        match directive {
            RealtimeDirective::Ignore => {}
            RealtimeDirective::Batch(items) => {
                if depth < MAX_DIRECTIVE_BATCH_DEPTH {
                    let next_depth = depth + 1;
                    for item in items.into_iter().rev() {
                        stack.push((item, next_depth));
                    }
                }
            }
            RealtimeDirective::InvalidateAll => {
                inner.state.with(|s| {
                    s.pending_tags.clear();
                    s.pending_coalesce_since_ms = None;
                });
                (inner.invalidate_all)();
            }
            RealtimeDirective::Resync => {
                dispatch_resync(inner);
            }
            RealtimeDirective::InvalidateTags(tags) => {
                if tags.is_empty() {
                    continue;
                }
                if inner.config.coalesce_ms == 0 {
                    (inner.invalidate_tags)(&tags);
                } else {
                    let now = (inner.now_ms)();
                    let wake = inner.state.with(|s| {
                        if s.closed {
                            return None;
                        }
                        let newly_armed = s.pending_coalesce_since_ms.is_none();
                        if newly_armed {
                            s.pending_coalesce_since_ms = Some(now);
                        }
                        for tag in tags {
                            if !s.pending_tags.contains(&tag) {
                                s.pending_tags.push(tag);
                            }
                        }
                        newly_armed.then(|| s.state_wake_cb.clone()).flatten()
                    });
                    if let Some(cb) = wake {
                        cb();
                    }
                }
            }
            RealtimeDirective::EntityPatch(patch) => {
                if let Some(ref entities) = inner.entities {
                    let _ = entities.apply_realtime_patch(patch);
                }
            }
            RealtimeDirective::EntitySnapshot { batches, stamp } => {
                if let Some(ref entities) = inner.entities {
                    let _ = entities.apply_multi_table_snapshot(batches, stamp);
                }
            }
        }
    }
}
