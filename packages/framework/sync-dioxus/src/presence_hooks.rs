//! Split-signal multiplayer presence hooks ([`use_presence`], [`use_presence_reader`]).
//!
//! Calling `use_presence` or `use_presence_reader` NEVER subscribes the calling component.
//! - `.online_count()` and `.peers_meta()` read ONLY `presence_meta_signal` (join/leave/meta).
//! - `.others()`, `.all()`, and `.cursors()` read ONLY `presence_cursor_signal` (30 Hz cursors).

use core::marker::PhantomData;

use dioxus_core::{use_drop, use_hook};
use dioxus_signals::{CopyValue, ReadableExt};
use nativeview_sync::{MaybeSend, MaybeSync, Shared, SyncError, SyncValue};

use crate::bridge::{consume_bridge, DioxusSyncBridge};
use crate::presence_state::{PeerCursor, PeerMeta, PeerPresence};

/// `Copy` read-only presence handle returned by [`use_presence_reader`].
pub struct UsePresenceReader<P> {
    bridge: CopyValue<DioxusSyncBridge>,
    _marker: PhantomData<fn() -> P>,
}

impl<P> Clone for UsePresenceReader<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P> Copy for UsePresenceReader<P> {}

impl<P> UsePresenceReader<P>
where
    P: SyncValue + MaybeSend + MaybeSync + 'static,
{
    /// Returns the number of online peers (subscribes ONLY to `presence_meta_signal`).
    pub fn online_count(&self) -> usize {
        let bridge = self.bridge.read();
        let _ = *bridge.presence_meta_signal().read();
        bridge.room().online_count()
    }

    /// Returns peer identities & metadata (subscribes ONLY to `presence_meta_signal` — 0 re-renders
    /// on 30 Hz remote cursor moves).
    pub fn peers_meta(&self) -> Shared<[PeerMeta<P>]> {
        let bridge = self.bridge.read();
        let _ = *bridge.presence_meta_signal().read();
        bridge.room().peers_meta::<P>()
    }

    /// Returns all remote peers' presence including cursors (subscribes to `presence_cursor_signal`).
    pub fn others(&self) -> Shared<[PeerPresence<P>]>
    where
        P: Clone,
    {
        let bridge = self.bridge.read();
        let _ = *bridge.presence_cursor_signal().read();
        bridge.room().others_presence::<P>()
    }

    /// Returns local + remote peers' presence including cursors (subscribes to both remote and
    /// local cursor signals).
    pub fn all(&self) -> Shared<[PeerPresence<P>]>
    where
        P: Clone,
    {
        let bridge = self.bridge.read();
        bridge.room().mark_local_cursor_watched();
        let _ = *bridge.presence_cursor_signal().read();
        let _ = *bridge.presence_local_cursor_signal().read();
        bridge.room().all_presence::<P>()
    }

    /// Returns remote peers that currently advertise cursor coordinates (zero CBOR decoding;
    /// subscribes to `presence_cursor_signal`).
    pub fn cursors(&self) -> Shared<[PeerCursor]> {
        let bridge = self.bridge.read();
        let _ = *bridge.presence_cursor_signal().read();
        bridge.room().remote_cursors()
    }
}

/// `Copy` read/write presence handle returned by [`use_presence`].
pub struct UsePresence<P> {
    bridge: CopyValue<DioxusSyncBridge>,
    _marker: PhantomData<fn() -> P>,
}

impl<P> Clone for UsePresence<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P> Copy for UsePresence<P> {}

impl<P> UsePresence<P>
where
    P: SyncValue + MaybeSend + MaybeSync + 'static,
{
    /// Updates the local peer's cursor coordinates (**0 heap allocations**, never subscribes caller,
    /// never triggers `presence_meta_signal` observers).
    #[inline]
    pub fn set_cursor(&self, x: f32, y: f32) {
        self.bridge.read().room().set_local_cursor(x, y);
    }

    /// Clears the local peer's cursor coordinates (e.g. pointer left canvas; **0 heap allocs**).
    #[inline]
    pub fn clear_cursor(&self) {
        self.bridge.read().room().clear_local_cursor();
    }

    /// Updates local custom metadata (silently ignores oversized payloads; use [`Self::try_set_meta`]
    /// to handle [`SyncError::PayloadTooLarge`]).
    pub fn set_meta(&self, meta: P) {
        let _ = self.try_set_meta(meta);
    }

    /// Fallible version of [`Self::set_meta`] enforcing the room's `max_presence_bytes` cap.
    pub fn try_set_meta(&self, meta: P) -> Result<(), SyncError> {
        self.bridge.read().room().set_local_meta(&meta)
    }

    /// Mutates the local peer's metadata in place and publishes the updated metadata.
    pub fn update_meta(&self, f: impl FnOnce(&mut P))
    where
        P: Default,
    {
        let mut current = self.bridge.read().room().decode_local_meta_or_default::<P>();
        f(&mut current);
        self.set_meta(current);
    }

    /// Returns the number of online peers (subscribes ONLY to `presence_meta_signal`).
    #[inline]
    pub fn online_count(&self) -> usize {
        self.as_reader().online_count()
    }

    /// Returns peer identities & metadata (subscribes ONLY to `presence_meta_signal`).
    #[inline]
    pub fn peers_meta(&self) -> Shared<[PeerMeta<P>]> {
        self.as_reader().peers_meta()
    }

    /// Returns remote peers' presence including cursors (subscribes to `presence_cursor_signal`).
    #[inline]
    pub fn others(&self) -> Shared<[PeerPresence<P>]>
    where
        P: Clone,
    {
        self.as_reader().others()
    }

    /// Returns local + remote peers' presence including cursors (subscribes to
    /// `presence_cursor_signal`).
    #[inline]
    pub fn all(&self) -> Shared<[PeerPresence<P>]>
    where
        P: Clone,
    {
        self.as_reader().all()
    }

    /// Returns remote peers' active cursor coordinates (subscribes to `presence_cursor_signal`).
    #[inline]
    pub fn cursors(&self) -> Shared<[PeerCursor]> {
        self.as_reader().cursors()
    }

    #[inline]
    pub fn as_reader(&self) -> UsePresenceReader<P> {
        UsePresenceReader {
            bridge: self.bridge,
            _marker: PhantomData,
        }
    }
}

/// Registers the local peer's presence with `initial()` metadata and returns a `Copy` handle for
/// cursor/metadata updates and split-signal presence reads.
///
/// Calling `use_presence` does **not** subscribe the calling component to any presence signal;
/// subscriptions happen lazily at the exact read site (`.online_count()`/`.peers_meta()` vs
/// `.others()`/`.all()`/`.cursors()`).
pub fn use_presence<P>(initial: impl FnOnce() -> P) -> UsePresence<P>
where
    P: SyncValue + Default + MaybeSend + MaybeSync + 'static,
{
    let bridge = consume_bridge();
    let mut init_opt = Some(initial);
    let bridge_val = use_hook(|| {
        if let Some(f) = init_opt.take() {
            let meta = f();
            let _ = bridge.room().register_local_presence(&meta);
        }
        CopyValue::new(bridge.clone())
    });

    use_drop(move || {
        bridge_val.read().room().unregister_local_presence();
    });

    UsePresence {
        bridge: bridge_val,
        _marker: PhantomData,
    }
}

/// Returns a read-only presence handle without registering local presence or subscribing on call.
pub fn use_presence_reader<P>() -> UsePresenceReader<P>
where
    P: SyncValue + MaybeSend + MaybeSync + 'static,
{
    let bridge = consume_bridge();
    let bridge_val = use_hook(|| CopyValue::new(bridge.clone()));
    UsePresenceReader {
        bridge: bridge_val,
        _marker: PhantomData,
    }
}
