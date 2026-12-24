//! Split-trigger multiplayer presence hooks ([`use_presence`], [`use_presence_reader`]).
//!
//! Metadata is what a peer says about itself. Who it is, the server says: `person` in the entries
//! here, and [`crate::use_people`].
//!
//! Calling `use_presence` or `use_presence_reader` NEVER subscribes the calling scope.
//! - `.online_count()` and `.peers_meta()` track ONLY `presence_meta_trigger` (join/leave/meta).
//! - `.others()`, `.cursors()`, and `.for_each_cursor(...)` track ONLY `presence_cursor_trigger`.
//! - `.all()` tracks both remote and local cursor triggers.

use core::marker::PhantomData;

use nativeview_reactive::{on_cleanup, StoredValue};
use nativeview_sync::{MaybeSend, MaybeSync, Shared, SyncError, SyncValue};

use crate::bridge::{consume_bridge, SyncBridge};
use crate::presence_state::{PeerCursor, PeerMeta, PeerPresence};

/// `Copy` read-only presence handle returned by [`use_presence_reader`].
pub struct UsePresenceReader<P: 'static> {
    bridge: StoredValue<SyncBridge>,
    _marker: PhantomData<fn() -> P>,
}

impl<P: 'static> Clone for UsePresenceReader<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: 'static> Copy for UsePresenceReader<P> {}

impl<P> UsePresenceReader<P>
where
    P: SyncValue + MaybeSend + MaybeSync + 'static,
{
    /// Returns the number of online peers (tracks ONLY `presence_meta_trigger`).
    #[inline]
    pub fn online_count(&self) -> usize {
        let (room, trig) = self
            .bridge
            .with(|b| (b.room().clone(), b.presence_meta_trigger()));
        trig.track();
        room.online_count()
    }

    /// Returns peer identities & metadata (tracks ONLY `presence_meta_trigger` — 0 effect runs on
    /// 30 Hz remote cursor moves).
    pub fn peers_meta(&self) -> Shared<[PeerMeta<P>]> {
        let (room, trig) = self
            .bridge
            .with(|b| (b.room().clone(), b.presence_meta_trigger()));
        trig.track();
        room.peers_meta::<P>()
    }

    /// Returns all remote peers' presence including cursors (tracks `presence_cursor_trigger`).
    pub fn others(&self) -> Shared<[PeerPresence<P>]>
    where
        P: Clone,
    {
        let (room, trig) = self
            .bridge
            .with(|b| (b.room().clone(), b.presence_cursor_trigger()));
        trig.track();
        room.others_presence::<P>()
    }

    /// Returns local + remote peers' presence including cursors (tracks both remote and local
    /// cursor triggers).
    pub fn all(&self) -> Shared<[PeerPresence<P>]>
    where
        P: Clone,
    {
        let (room, remote_trig, local_trig) = self.bridge.with(|b| {
            (
                b.room().clone(),
                b.presence_cursor_trigger(),
                b.presence_local_cursor_trigger(),
            )
        });
        room.mark_local_cursor_watched();
        remote_trig.track();
        local_trig.track();
        room.all_presence::<P>()
    }

    /// Returns remote peers that currently advertise cursor coordinates (zero CBOR decoding;
    /// tracks `presence_cursor_trigger`).
    pub fn cursors(&self) -> Shared<[PeerCursor]> {
        let (room, trig) = self
            .bridge
            .with(|b| (b.room().clone(), b.presence_cursor_trigger()));
        trig.track();
        room.remote_cursors()
    }

    /// Visits every active remote cursor directly with **0 heap allocations** (tracks ONLY
    /// `presence_cursor_trigger`).
    #[inline]
    pub fn for_each_cursor(&self, f: impl FnMut(PeerCursor)) {
        let (room, trig) = self
            .bridge
            .with(|b| (b.room().clone(), b.presence_cursor_trigger()));
        trig.track();
        room.for_each_remote_cursor(f);
    }
}

/// `Copy` read/write presence handle returned by [`use_presence`].
pub struct UsePresence<P: 'static> {
    bridge: StoredValue<SyncBridge>,
    _marker: PhantomData<fn() -> P>,
}

impl<P: 'static> Clone for UsePresence<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: 'static> Copy for UsePresence<P> {}

impl<P> UsePresence<P>
where
    P: SyncValue + MaybeSend + MaybeSync + 'static,
{
    /// Updates the local peer's cursor coordinates (**0 heap allocations**, never subscribes caller,
    /// never triggers `presence_meta_trigger` observers).
    #[inline]
    pub fn set_cursor(&self, x: f32, y: f32) {
        self.bridge.with(|b| b.room().set_local_cursor(x, y));
    }

    /// Clears the local peer's cursor coordinates (**0 heap allocations**).
    #[inline]
    pub fn clear_cursor(&self) {
        self.bridge.with(|b| b.room().clear_local_cursor());
    }

    /// Updates local custom metadata (ignores oversized payloads; use [`Self::try_set_meta`] to
    /// handle [`SyncError::PayloadTooLarge`]).
    #[inline]
    pub fn set_meta(&self, meta: P) {
        let _ = self.try_set_meta(meta);
    }

    /// Fallible version of [`Self::set_meta`] enforcing the room's `max_presence_bytes` cap.
    pub fn try_set_meta(&self, meta: P) -> Result<(), SyncError> {
        let room = self.bridge.with(|b| b.room().clone());
        room.set_local_meta(&meta)
    }

    /// Mutates the local peer's metadata in place and publishes the updated metadata.
    pub fn update_meta(&self, f: impl FnOnce(&mut P))
    where
        P: Default,
    {
        let room = self.bridge.with(|b| b.room().clone());
        let mut current = room.decode_local_meta_or_default::<P>();
        f(&mut current);
        let _ = room.set_local_meta(&current);
    }

    /// Returns the number of online peers (tracks ONLY `presence_meta_trigger`).
    #[inline]
    pub fn online_count(&self) -> usize {
        self.as_reader().online_count()
    }

    /// Returns peer identities & metadata (tracks ONLY `presence_meta_trigger`).
    #[inline]
    pub fn peers_meta(&self) -> Shared<[PeerMeta<P>]> {
        self.as_reader().peers_meta()
    }

    /// Returns remote peers' presence including cursors (tracks `presence_cursor_trigger`).
    #[inline]
    pub fn others(&self) -> Shared<[PeerPresence<P>]>
    where
        P: Clone,
    {
        self.as_reader().others()
    }

    /// Returns local + remote peers' presence including cursors.
    #[inline]
    pub fn all(&self) -> Shared<[PeerPresence<P>]>
    where
        P: Clone,
    {
        self.as_reader().all()
    }

    /// Returns remote peers' active cursor coordinates (tracks `presence_cursor_trigger`).
    #[inline]
    pub fn cursors(&self) -> Shared<[PeerCursor]> {
        self.as_reader().cursors()
    }

    /// Visits every active remote cursor directly with **0 heap allocations**.
    #[inline]
    pub fn for_each_cursor(&self, f: impl FnMut(PeerCursor)) {
        self.as_reader().for_each_cursor(f);
    }

    /// Downgrades this read/write handle into a read-only [`UsePresenceReader`].
    #[inline]
    pub fn as_reader(&self) -> UsePresenceReader<P> {
        UsePresenceReader {
            bridge: self.bridge,
            _marker: PhantomData,
        }
    }
}

/// Registers the local peer's presence with `initial()` metadata and returns a `Copy` handle for
/// cursor/metadata updates and split-trigger presence reads.
pub fn use_presence<P>(initial: impl FnOnce() -> P) -> UsePresence<P>
where
    P: SyncValue + Default + MaybeSend + MaybeSync + 'static,
{
    let bridge = consume_bridge();
    let meta = initial();
    let _ = bridge.room().register_local_presence(&meta);
    let room_for_drop = bridge.room().clone();
    let bridge_val = StoredValue::new(bridge);

    on_cleanup(move || {
        room_for_drop.unregister_local_presence();
    });

    UsePresence {
        bridge: bridge_val,
        _marker: PhantomData,
    }
}

/// Returns a read-only presence handle without registering local presence or subscribing on call.
#[inline]
pub fn use_presence_reader<P>() -> UsePresenceReader<P>
where
    P: SyncValue + MaybeSend + MaybeSync + 'static,
{
    let bridge_val = StoredValue::new(consume_bridge());
    UsePresenceReader {
        bridge: bridge_val,
        _marker: PhantomData,
    }
}
