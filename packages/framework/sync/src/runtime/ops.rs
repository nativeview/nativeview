//! Typed CRDT read/write operations and split local/remote presence operations on [`RoomHandle`].

use core::any::TypeId;

use crate::handles::SharedAny;
use crate::presence::state::{PeerCursor, PeerMeta, PeerPresence};
use crate::{
    decode_presence_meta, encode_presence_meta_into, CrdtRecord, MaybeSend, MaybeSync, OpId,
    PeerId, PresenceFrameView, PresenceOp, PresenceTable, RoomId, Shared, StateKey, SyncClient,
    SyncDoc, SyncError, SyncFrame, SyncKey, SyncListKey, SyncRejectReason, SyncSlotId, SyncValue,
    MAX_PRESENCE_PAYLOAD_BYTES,
};

use super::{OutboundWakeKind, RoomHandle, SyncListItem, SyncRoomBackend};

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

    /// Pops the next outbound [`SyncFrame`] when backed by a [`SyncClient`].
    pub fn pop_sync_outbound(&self) -> Option<SyncFrame> {
        self.0.state.with(|st| match &mut st.backend {
            SyncRoomBackend::Client(c) => c.pop_sync_outbound(),
            SyncRoomBackend::InProcess(_) => None,
        })
    }

    /// Pushes an unsent [`SyncFrame`] back to the front of the outbound queue on transient send failure.
    pub fn requeue_sync_outbound_front(&self, frame: SyncFrame) {
        self.0.state.with(|st| {
            if let SyncRoomBackend::Client(c) = &mut st.backend {
                c.requeue_sync_outbound_front(frame);
            }
        });
    }

    /// Drains server-originated records produced by UI mutations in `InProcess` host mode.
    pub fn take_host_records(&self, out: &mut Vec<CrdtRecord>) -> usize {
        self.0.state.with(|st| match &mut st.backend {
            SyncRoomBackend::InProcess(ip) => {
                let n = ip.host_records.len();
                out.append(&mut ip.host_records);
                n
            }
            SyncRoomBackend::Client(_) => 0,
        })
    }

    /// Reads and caches a typed LWW value by dense [`SyncSlotId`] (0 allocs on warm hit).
    pub fn read_lww_typed_slot<T>(&self, slot: SyncSlotId) -> Result<Option<Shared<T>>, SyncError>
    where
        T: SyncValue + MaybeSend + MaybeSync + 'static,
    {
        self.0
            .state
            .with(|st| st.backend.doc_mut().read_lww_typed_slot::<T>(slot))
    }

    /// Reads a `Copy` scalar LWW value directly from `SyncDoc`'s slot table with **0 heap
    /// allocations** even on fresh writes.
    #[inline]
    pub fn read_lww_copy_slot<T>(&self, slot: SyncSlotId) -> Option<T>
    where
        T: SyncValue + Copy,
    {
        self.0.state.with(|st| {
            st.backend
                .doc()
                .read_lww_scalar_slot(slot)
                .and_then(|v| T::from_crdt_value(v).ok())
        })
    }

    /// Clones the current LWW value for `slot` (falling back to `default`), mutates it outside the
    /// runtime lock via `f`, and writes it optimistically to `key`.
    pub fn update_lww_with_fallback<T>(
        &self,
        slot: SyncSlotId,
        key: SyncKey<T>,
        default: &T,
        f: impl FnOnce(&mut T),
    ) -> Result<OpId, SyncError>
    where
        T: SyncValue + Clone + MaybeSend + MaybeSync + 'static,
    {
        let mut next = match self.read_lww_typed_slot::<T>(slot) {
            Ok(Some(v)) => (*v).clone(),
            _ => default.clone(),
        };
        f(&mut next);
        self.set_lww(key, &next)
    }

    /// Writes a typed LWW register value optimistically (or directly in `InProcess` mode).
    pub fn set_lww<T: SyncValue>(&self, key: SyncKey<T>, value: &T) -> Result<OpId, SyncError> {
        let (res, wake, outbound) = self.0.state.with(|st| {
            let now_ms = st.clock.now_ms();
            let res = match &mut st.backend {
                SyncRoomBackend::Client(c) => c.set_lww(key.state_key(), value, now_ms),
                SyncRoomBackend::InProcess(ip) => {
                    ip.doc.set_lww(key.state_key(), value, now_ms).map(|rec| {
                        let op = match &rec {
                            CrdtRecord::LwwSet { op_id, .. } => *op_id,
                            _ => OpId::ZERO,
                        };
                        ip.host_records.push(rec);
                        op
                    })
                }
            };
            let changed = res.is_ok();
            let dirty = st.backend.doc().has_dirty_slots();
            let wake = st.sync_versions_and_pick_wake(dirty);
            let outbound = changed.then(|| st.outbound_cb()).flatten();
            (res, wake, outbound)
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbound {
            cb(OutboundWakeKind::SyncDelta);
        }
        res
    }

    /// Reads and caches a typed RGA list snapshot `Shared<[SyncListItem<T>]>` (0 allocs when warm).
    pub fn read_rga_items_slot<T>(&self, slot: SyncSlotId) -> Shared<[SyncListItem<T>]>
    where
        T: SyncValue + MaybeSend + MaybeSync + 'static,
    {
        self.0.state.with(|st| {
            let idx = slot.index();
            let ver = st.backend.doc().meta(slot).map_or(0, |m| m.data_version);
            let ty = TypeId::of::<T>();
            if let Some(Some((cached_ver, cached_ty, any))) = st.list_caches.get(idx)
                && *cached_ver == ver
                && *cached_ty == ty
                && let Some(hit) = any.downcast::<Shared<[SyncListItem<T>]>>()
            {
                return Shared::clone(&*hit);
            }
            let items: Vec<SyncListItem<T>> = st
                .backend
                .doc()
                .read_rga_slot(slot)
                .map(|list| {
                    list.iter_visible()
                        .filter_map(|node| {
                            T::from_crdt_value(&node.value)
                                .ok()
                                .map(|value| SyncListItem { id: node.id, value })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let built: Shared<[SyncListItem<T>]> = Shared::from(items);
            if idx >= st.list_caches.len() {
                st.list_caches.resize_with(idx + 1, || None);
            }
            let boxed = Shared::new(Shared::clone(&built));
            st.list_caches[idx] = Some((ver, ty, SharedAny::from_shared(boxed)));
            built
        })
    }

    /// Returns the number of visible items in an RGA list slot without decoding.
    #[inline]
    pub fn read_rga_len_slot(&self, slot: SyncSlotId) -> usize {
        self.0.state.with(|st| {
            st.backend
                .doc()
                .read_rga_slot(slot)
                .map_or(0, |l| l.visible_len())
        })
    }

    /// Appends `value` to the synced RGA list at `key`.
    pub fn rga_push<T: SyncValue>(&self, key: SyncListKey<T>, value: &T) -> Result<OpId, SyncError> {
        self.mutate_list(
            |c| c.rga_push(key.state_key(), value),
            |d| d.rga_push(key.state_key(), value),
        )
    }

    /// Inserts `value` at visible position `index` (clamped) in the synced RGA list at `key`.
    pub fn rga_insert_at<T: SyncValue>(
        &self,
        key: SyncListKey<T>,
        index: usize,
        value: &T,
    ) -> Result<OpId, SyncError> {
        self.mutate_list(
            |c| c.rga_insert_at(key.state_key(), index, value),
            |d| d.rga_insert_at(key.state_key(), index, value),
        )
    }

    /// Inserts `value` immediately after `after` (`None` = head) in the synced RGA list at `key`.
    pub fn rga_insert_after<T: SyncValue>(
        &self,
        key: SyncListKey<T>,
        after: Option<OpId>,
        value: &T,
    ) -> Result<OpId, SyncError> {
        self.mutate_list(
            |c| c.rga_insert_after(key.state_key(), after, value),
            |d| d.rga_insert_after(key.state_key(), after, value),
        )
    }

    /// Tombstones the item identified by `target` in the synced RGA list at `key`.
    pub fn rga_remove<T>(&self, key: SyncListKey<T>, target: OpId) -> Result<OpId, SyncError> {
        self.mutate_list(
            |c| c.rga_delete(key.state_key(), target),
            |d| {
                d.rga_delete(key.state_key(), target).map(|rec| {
                    let op = match &rec {
                        CrdtRecord::RgaDelete { remove_op, .. } => *remove_op,
                        _ => OpId::ZERO,
                    };
                    (op, rec)
                })
            },
        )
    }

    fn mutate_list(
        &self,
        on_client: impl FnOnce(&mut SyncClient) -> Result<OpId, SyncError>,
        on_doc: impl FnOnce(&mut SyncDoc) -> Result<(OpId, CrdtRecord), SyncError>,
    ) -> Result<OpId, SyncError> {
        let (res, wake, outbound) = self.0.state.with(|st| {
            let res = match &mut st.backend {
                SyncRoomBackend::Client(c) => on_client(c),
                SyncRoomBackend::InProcess(ip) => on_doc(&mut ip.doc).map(|(op, rec)| {
                    ip.host_records.push(rec);
                    op
                }),
            };
            let changed = res.is_ok();
            let dirty = st.backend.doc().has_dirty_slots();
            let wake = st.sync_versions_and_pick_wake(dirty);
            let outbound = changed.then(|| st.outbound_cb()).flatten();
            (res, wake, outbound)
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbound {
            cb(OutboundWakeKind::SyncDelta);
        }
        res
    }

    /// Reads the signed value of a `PnCounter` slot (defaults to `0` if empty).
    #[inline]
    pub fn read_pn_counter_slot(&self, slot: SyncSlotId) -> i64 {
        self.0
            .state
            .with(|st| st.backend.doc().read_pn_counter_slot(slot).unwrap_or(0))
    }

    /// Increments the synced `PnCounter` at `key` by `delta`.
    pub fn pn_increment(&self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        self.mutate_counter(
            |c| c.pn_increment(key, delta),
            |d| d.pn_increment(key, delta),
        )
    }

    /// Decrements the synced `PnCounter` at `key` by `delta`.
    pub fn pn_decrement(&self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        self.mutate_counter(
            |c| c.pn_decrement(key, delta),
            |d| d.pn_decrement(key, delta),
        )
    }

    fn mutate_counter(
        &self,
        on_client: impl FnOnce(&mut SyncClient) -> Result<OpId, SyncError>,
        on_doc: impl FnOnce(&mut SyncDoc) -> Result<CrdtRecord, SyncError>,
    ) -> Result<OpId, SyncError> {
        let (res, wake, outbound) = self.0.state.with(|st| {
            let res = match &mut st.backend {
                SyncRoomBackend::Client(c) => on_client(c),
                SyncRoomBackend::InProcess(ip) => on_doc(&mut ip.doc).map(|rec| {
                    let op = match &rec {
                        CrdtRecord::PnCounterSet { op_id, .. } => *op_id,
                        _ => OpId::ZERO,
                    };
                    ip.host_records.push(rec);
                    op
                }),
            };
            let changed = res.is_ok();
            let dirty = st.backend.doc().has_dirty_slots();
            let wake = st.sync_versions_and_pick_wake(dirty);
            let outbound = changed.then(|| st.outbound_cb()).flatten();
            (res, wake, outbound)
        });
        if let Some(cb) = wake {
            cb();
        }
        if let Some(cb) = outbound {
            cb(OutboundWakeKind::SyncDelta);
        }
        res
    }

    /// Returns `true` if `key` has unacknowledged optimistic mutations pending server `SyncAck`.
    #[inline]
    pub fn is_key_pending_ack(&self, key: StateKey) -> bool {
        self.0.state.with(|st| match &st.backend {
            SyncRoomBackend::Client(c) => c.is_key_pending_ack(key),
            SyncRoomBackend::InProcess(_) => false,
        })
    }

    /// Returns the most recent server [`SyncRejectReason`] recorded for `key`, if any.
    #[inline]
    pub fn last_rejected_for_key(&self, key: StateKey) -> Option<SyncRejectReason> {
        self.0.state.with(|st| match &st.backend {
            SyncRoomBackend::Client(c) => c.last_rejected_for_key(key),
            SyncRoomBackend::InProcess(_) => None,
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
                cursor_ver,
                local_cursor_ver,
                local_peer,
                &st.local_presence,
                st.backend.presence(),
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
