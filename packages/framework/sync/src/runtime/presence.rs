//! Split local/remote presence ingestion, throttling, and cached snapshot queries on [`RoomHandle`].

use crate::presence::state::{PeerCursor, PeerMeta, PeerPresence};
use crate::{
    MAX_PRESENCE_PAYLOAD_BYTES, MaybeSend, MaybeSync, PeerId, PresenceFrameView, PresenceOp,
    PresenceTable, RoomId, Shared, SyncError, SyncValue, decode_presence_meta,
    encode_presence_meta_into,
};

use super::{OutboundWakeKind, RoomHandle, SyncRoomBackend};

impl RoomHandle {
    /// Ingests raw `PresenceFrame` bytes (0 heap allocations in steady state) and wakes ONLY the
    /// affected split presence channel (`presence_cursor` alone for pure cursor moves).
    pub fn ingest_presence_bytes(&self, bytes: &[u8], now_ms: u64) -> Result<usize, SyncError> {
        let (res, wake) = self.0.state.with(|st| {
            let res = match &mut st.backend {
                SyncRoomBackend::Client(c) => c.handle_presence_bytes(bytes, now_ms),
                SyncRoomBackend::InProcess(ip) => ingest_presence_into_table(
                    ip.room_id,
                    ip.doc.local_peer(),
                    &mut ip.presence,
                    bytes,
                    now_ms,
                ),
            };
            let wake = st.sync_versions_and_pick_wake(false);
            (res, wake)
        });
        if let Some(cb) = wake {
            cb();
        }
        res
    }

    /// Polls the client presence throttler into `dst` (0 heap allocations).
    pub fn poll_presence_into(
        &self,
        now_ms: u64,
        dst: &mut [u8],
    ) -> Result<Option<usize>, SyncError> {
        self.0.state.with(|st| match &mut st.backend {
            SyncRoomBackend::Client(c) => c.poll_presence_into(now_ms, dst),
            SyncRoomBackend::InProcess(_) => Ok(None),
        })
    }

    /// Registers a local presence holder with initial metadata `initial`.
    pub fn register_local_presence<P: SyncValue>(&self, initial: &P) -> Result<(), SyncError> {
        let mut stack_buf = [0u8; MAX_PRESENCE_PAYLOAD_BYTES];
        let len = encode_presence_meta_into(initial, &mut stack_buf)?;
        let (res, wake, outbound) = self.0.state.with(|st| {
            st.local_presence.holders = st.local_presence.holders.saturating_add(1);
            let newly_registered = !st.local_presence.registered;
            st.local_presence.registered = true;
            if newly_registered {
                st.local_presence.meta_dirty = true;
                st.local_presence.cursor_dirty = true;
            }
            let meta_bytes = &stack_buf[..len];
            let res = if let SyncRoomBackend::Client(c) = &mut st.backend {
                c.set_presence_meta(meta_bytes)
            } else {
                Ok(())
            };
            if res.is_ok() {
                let _ = st.local_presence.set_meta_bytes(meta_bytes);
            }
            let wake = st.sync_versions_and_pick_wake(false);
            let outbound = res.is_ok().then(|| st.outbound_cb()).flatten();
            (res, wake, outbound)
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbound {
            cb(OutboundWakeKind::Presence);
        }
        res
    }

    /// Unregisters one local presence holder, clearing local presence when the last holder drops.
    pub fn unregister_local_presence(&self) {
        let (wake, outbound) = self.0.state.with(|st| {
            st.local_presence.holders = st.local_presence.holders.saturating_sub(1);
            let mut left = false;
            if st.local_presence.holders == 0 && st.local_presence.registered {
                st.local_presence.registered = false;
                st.local_presence.has_cursor = false;
                st.local_presence.cursor_x_bits = 0;
                st.local_presence.cursor_y_bits = 0;
                st.local_presence.meta_len = 0;
                st.local_presence.meta_dirty = true;
                st.local_presence.cursor_dirty = true;
                if let SyncRoomBackend::Client(c) = &mut st.backend {
                    c.throttler_mut().clear_and_leave();
                }
                left = true;
            }
            let wake = st.sync_versions_and_pick_wake(false);
            let outbound = left.then(|| st.outbound_cb()).flatten();
            (wake, outbound)
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbound {
            cb(OutboundWakeKind::Presence);
        }
    }

    /// Updates local cursor coordinates (**0 heap allocations**, never bumps `presence_meta_version`).
    #[inline]
    pub fn set_local_cursor(&self, x: f32, y: f32) {
        let (wake, outbound) = self.0.state.with(|st| {
            if let SyncRoomBackend::Client(c) = &mut st.backend {
                c.set_cursor(x, y);
            }
            if !st.local_presence.set_cursor(x, y) {
                return (None, None);
            }
            let wake = st.sync_versions_and_pick_wake(false);
            let outbound = st.outbound_cb();
            (wake, outbound)
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbound {
            cb(OutboundWakeKind::Presence);
        }
    }

    /// Clears local cursor coordinates (**0 heap allocations**, schedules immediate throttler flush).
    #[inline]
    pub fn clear_local_cursor(&self) {
        let (wake, outbound) = self.0.state.with(|st| {
            if let SyncRoomBackend::Client(c) = &mut st.backend {
                c.clear_cursor();
            }
            if !st.local_presence.clear_cursor() {
                return (None, None);
            }
            let wake = st.sync_versions_and_pick_wake(false);
            let outbound = st.outbound_cb();
            (wake, outbound)
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbound {
            cb(OutboundWakeKind::Presence);
        }
    }

    /// Updates local peer presence metadata (bumps `presence_meta_version` & `presence_cursor_version`).
    pub fn set_local_meta<P: SyncValue>(&self, meta: &P) -> Result<(), SyncError> {
        let mut stack_buf = [0u8; MAX_PRESENCE_PAYLOAD_BYTES];
        let len = encode_presence_meta_into(meta, &mut stack_buf)?;
        let meta_bytes = &stack_buf[..len];
        let (res, wake, outbound) = self.0.state.with(|st| {
            if let SyncRoomBackend::Client(c) = &mut st.backend
                && let Err(e) = c.set_presence_meta(meta_bytes)
            {
                return (Err(e), None, None);
            }
            let changed = match st.local_presence.set_meta_bytes(meta_bytes) {
                Ok(c) => c,
                Err(e) => return (Err(e), None, None),
            };
            if !st.local_presence.registered {
                st.local_presence.registered = true;
                st.local_presence.meta_dirty = true;
            }
            let wake = st.sync_versions_and_pick_wake(false);
            let outbound = changed.then(|| st.outbound_cb()).flatten();
            (Ok(()), wake, outbound)
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbound {
            cb(OutboundWakeKind::Presence);
        }
        res
    }

    /// Decodes the local peer's stored presence metadata, falling back to `P::default()`.
    pub fn decode_local_meta_or_default<P: SyncValue + Default>(&self) -> P {
        self.0.state.with(|st| {
            decode_presence_meta::<P>(st.local_presence.meta_slice()).unwrap_or_default()
        })
    }

    /// Returns the count of online peers (remote active peers plus registered local peer).
    #[inline]
    pub fn online_count(&self) -> usize {
        self.0.state.with(|st| {
            let local_peer = st.backend.peer_id();
            let remote_count = st.backend.presence().active_count();
            let local_already_in_table = st.backend.presence().get(local_peer).is_some();
            remote_count + usize::from(st.local_presence.registered && !local_already_in_table)
        })
    }

    /// Returns a cached snapshot of peer identities and decoded metadata `P`.
    pub fn peers_meta<P>(&self) -> Shared<[PeerMeta<P>]>
    where
        P: SyncValue + MaybeSend + MaybeSync + 'static,
    {
        self.0.state.with(|st| {
            let ver = st.presence_meta_version;
            let local_peer = st.backend.peer_id();
            st.presence_caches.get_or_build_peers_meta::<P>(
                ver,
                local_peer,
                &st.local_presence,
                st.backend.presence(),
                st.backend.people(),
            )
        })
    }

    /// Returns a cached presence snapshot (metadata + cursors) for all remote peers.
    pub fn others_presence<P>(&self) -> Shared<[PeerPresence<P>]>
    where
        P: SyncValue + Clone + MaybeSend + MaybeSync + 'static,
    {
        self.0.state.with(|st| {
            let meta_ver = st.presence_meta_version;
            let cursor_ver = st.presence_cursor_version;
            let local_peer = st.backend.peer_id();
            st.presence_caches.get_or_build_others::<P>(
                meta_ver,
                cursor_ver,
                local_peer,
                &st.local_presence,
                st.backend.presence(),
                st.backend.people(),
            )
        })
    }

    /// Returns a cached presence snapshot (metadata + cursors) for local and remote peers.
    pub fn all_presence<P>(&self) -> Shared<[PeerPresence<P>]>
    where
        P: SyncValue + Clone + MaybeSend + MaybeSync + 'static,
    {
        self.0.state.with(|st| {
            let meta_ver = st.presence_meta_version;
            let cursor_ver = st.presence_cursor_version;
            let local_cursor_ver = st.presence_local_cursor_version;
            let local_peer = st.backend.peer_id();
            st.presence_caches.get_or_build_all::<P>(
                meta_ver,
                (cursor_ver, local_cursor_ver),
                local_peer,
                &st.local_presence,
                st.backend.presence(),
                st.backend.people(),
            )
        })
    }

    /// Returns a cached slice of active remote [`PeerCursor`] coordinates (zero CBOR decode).
    pub fn remote_cursors(&self) -> Shared<[PeerCursor]> {
        self.0.state.with(|st| {
            let ver = st.presence_cursor_version;
            let local_peer = st.backend.peer_id();
            st.presence_caches
                .get_or_build_cursors(ver, local_peer, st.backend.presence())
        })
    }

    /// Visits every active remote peer cursor directly from `PresenceTable` with **0 heap
    /// allocations** (ideal for 30 Hz cursor overlay effects).
    #[inline]
    pub fn for_each_remote_cursor(&self, mut f: impl FnMut(PeerCursor)) {
        self.0.state.with(|st| {
            let local_peer = st.backend.peer_id();
            for (slot, _) in st.backend.presence().iter_active() {
                if slot.peer_id == local_peer {
                    continue;
                }
                if let Some((x, y)) = slot.cursor() {
                    f(PeerCursor {
                        peer_id: slot.peer_id,
                        x,
                        y,
                    });
                }
            }
        });
    }
}

fn ingest_presence_into_table(
    room_id: RoomId,
    local_peer: PeerId,
    table: &mut PresenceTable,
    bytes: &[u8],
    now_ms: u64,
) -> Result<usize, SyncError> {
    let view = PresenceFrameView::decode(bytes)?;
    if view.header.room_id != room_id {
        return Err(SyncError::RoomMismatch {
            expected: room_id,
            actual: view.header.room_id,
        });
    }
    let mut applied = 0usize;
    for entry in view.entries() {
        if entry.header.peer_id == local_peer {
            continue;
        }
        match view.header.op {
            PresenceOp::PeerLeft => {
                if table.remove_peer_at(entry.header.peer_id, now_ms) {
                    applied += 1;
                }
            }
            PresenceOp::BatchSnapshot => {
                let _ = table.ingest_snapshot_entry(entry, now_ms)?;
                applied += 1;
            }
            PresenceOp::Update => {
                let _ = table.ingest_update(None, entry, now_ms)?;
                applied += 1;
            }
        }
    }
    Ok(applied)
}
