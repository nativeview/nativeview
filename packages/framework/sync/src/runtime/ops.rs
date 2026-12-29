//! Typed CRDT read/write and sync-outbox operations on [`RoomHandle`].

use core::any::TypeId;

use crate::handles::SharedAny;
use crate::{
    CrdtRecord, MaybeSend, MaybeSync, OpId, Shared, StateKey, SyncClient, SyncDoc, SyncError,
    SyncFrame, SyncKey, SyncListKey, SyncRejectReason, SyncSlotId, SyncValue,
};

use super::{OutboundWakeKind, RoomHandle, RuntimeState, SyncListItem, SyncRoomBackend};

impl RoomHandle {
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
                let rejections = &mut ip.key_rejections;
                for record in &ip.host_records {
                    ip.doc.each_key(record, |key| {
                        rejections.remove(&key);
                    });
                }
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

    /// Runs a local write, then wakes the UI for changed slots and the transport for new records.
    pub(super) fn commit<R>(
        &self,
        write: impl FnOnce(&mut RuntimeState) -> Result<R, SyncError>,
    ) -> Result<R, SyncError> {
        let (res, wake, outbound) = self.0.state.with(|st| {
            let res = write(st);
            let dirty = st.backend.doc().has_dirty_slots();
            let wake = st.sync_versions_and_pick_wake(dirty);
            let outbound = res.is_ok().then(|| st.outbound_cb()).flatten();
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

    /// Commits one record through the client, or directly into an in-process document.
    fn commit_record(
        &self,
        key: StateKey,
        on_client: impl FnOnce(&mut SyncClient, u64) -> Result<OpId, SyncError>,
        on_doc: impl FnOnce(&mut SyncDoc, u64) -> Result<CrdtRecord, SyncError>,
    ) -> Result<OpId, SyncError> {
        self.commit(|st| {
            let now_ms = st.clock.now_ms();
            match &mut st.backend {
                SyncRoomBackend::Client(c) => on_client(c, now_ms),
                SyncRoomBackend::InProcess(ip) => {
                    ip.note_before(key);
                    let rec = on_doc(&mut ip.doc, now_ms)?;
                    let op = rec.op_ids().id;
                    ip.host_records.push(rec);
                    Ok(op)
                }
            }
        })
    }

    /// Writes a typed LWW register value optimistically (or directly in `InProcess` mode).
    pub fn set_lww<T: SyncValue>(&self, key: SyncKey<T>, value: &T) -> Result<OpId, SyncError> {
        self.commit_record(
            key.state_key(),
            |c, now_ms| c.set_lww(key.state_key(), value, now_ms),
            |d, now_ms| d.set_lww(key.state_key(), value, now_ms),
        )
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
    pub fn rga_push<T: SyncValue>(
        &self,
        key: SyncListKey<T>,
        value: &T,
    ) -> Result<OpId, SyncError> {
        self.commit_record(
            key.state_key(),
            |c, _| c.rga_push(key.state_key(), value),
            |d, _| Ok(d.rga_push(key.state_key(), value)?.1),
        )
    }

    /// Inserts `value` at visible position `index` (clamped) in the synced RGA list at `key`.
    pub fn rga_insert_at<T: SyncValue>(
        &self,
        key: SyncListKey<T>,
        index: usize,
        value: &T,
    ) -> Result<OpId, SyncError> {
        self.commit_record(
            key.state_key(),
            |c, _| c.rga_insert_at(key.state_key(), index, value),
            |d, _| Ok(d.rga_insert_at(key.state_key(), index, value)?.1),
        )
    }

    /// Inserts `value` immediately after `after` (`None` = head) in the synced RGA list at `key`.
    pub fn rga_insert_after<T: SyncValue>(
        &self,
        key: SyncListKey<T>,
        after: Option<OpId>,
        value: &T,
    ) -> Result<OpId, SyncError> {
        self.commit_record(
            key.state_key(),
            |c, _| c.rga_insert_after(key.state_key(), after, value),
            |d, _| Ok(d.rga_insert_after(key.state_key(), after, value)?.1),
        )
    }

    /// Tombstones the item identified by `target` in the synced RGA list at `key`.
    pub fn rga_remove<T>(&self, key: SyncListKey<T>, target: OpId) -> Result<OpId, SyncError> {
        self.commit_record(
            key.state_key(),
            |c, _| c.rga_delete(key.state_key(), target),
            |d, _| d.rga_delete(key.state_key(), target),
        )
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
        self.commit_record(
            key,
            |c, _| c.pn_increment(key, delta),
            |d, _| d.pn_increment(key, delta),
        )
    }

    /// Decrements the synced `PnCounter` at `key` by `delta`.
    pub fn pn_decrement(&self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        self.commit_record(
            key,
            |c, _| c.pn_decrement(key, delta),
            |d, _| d.pn_decrement(key, delta),
        )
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
            SyncRoomBackend::InProcess(ip) => ip.key_rejections.get(&key).copied(),
        })
    }
}
