//! Frames from the room on their way into a [`RoomHandle`].

use nativeview_crdt::OpIdShift;

use super::{OutboundWakeKind, RoomHandle, SyncRoomBackend};
use crate::error::SyncError;
use crate::wire::{SyncBody, SyncFrame};

impl RoomHandle {
    /// Ingests a frame as bytes of at most `max_delta_bytes`. A room that speaks another version is
    /// noticed ([`crate::SyncClient::handle_sync_bytes`]).
    pub fn ingest_sync_bytes(
        &self,
        bytes: &[u8],
        max_delta_bytes: usize,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        self.ingest(|backend| match backend {
            SyncRoomBackend::Client(c) => c.handle_sync_bytes(bytes, max_delta_bytes, now_ms),
            SyncRoomBackend::InProcess(_) => {
                in_process(backend, SyncFrame::decode(bytes, max_delta_bytes)?, now_ms)
            }
        })
    }

    /// Ingests a decoded [`SyncFrame`] into the room runtime and wakes UI on change.
    pub fn ingest_sync_frame(&self, frame: SyncFrame, now_ms: u64) -> Result<(), SyncError> {
        self.ingest(|backend| match backend {
            SyncRoomBackend::Client(c) => c.handle_sync_frame(frame, now_ms),
            SyncRoomBackend::InProcess(_) => in_process(backend, frame, now_ms),
        })
    }

    /// How the operations made before joining were renumbered, once. `None` in almost all cases.
    ///
    /// It happens when a peer comes back under its old id without its local state and edits before
    /// the room has answered. The undo history of this handle follows by itself. **An app that keeps
    /// ids of its own from that time has to move them**: a [`TextAnchor`](nativeview_crdt::text::TextAnchor)
    /// of a comment, a stored selection, an operation id. Ask after the status became
    /// [`crate::RoomStatus::Connected`], before using them.
    ///
    /// ```rust
    /// use nativeview_sync::{PeerId, RoomHandle, RoomId, SyncTextKey, text::AnchorBias};
    ///
    /// let room = RoomHandle::local_client(RoomId::of("doc"), PeerId::new(1));
    /// let body = SyncTextKey::of("body");
    /// room.edit_text(body, false, |e| e.insert(0, "typed before joining"))?;
    /// let mut comment = room.text_anchor(body, 5, AnchorBias::Left)?;
    /// // … the room answers …
    /// if let Some(shift) = room.take_renumbered() {
    ///     shift.id(&mut comment.id);
    /// }
    /// # Ok::<(), nativeview_sync::SyncError>(())
    /// ```
    pub fn take_renumbered(&self) -> Option<OpIdShift> {
        self.0.state.with(|st| st.renumbered.take())
    }

    /// Lets the backend handle something from the room, then wakes the UI for what changed and the
    /// transport for what is to be sent.
    fn ingest(
        &self,
        handle: impl FnOnce(&mut SyncRoomBackend) -> Result<(), SyncError>,
    ) -> Result<(), SyncError> {
        let (res, wake, outbound) = self.0.state.with(|st| {
            let res = handle(&mut st.backend);
            let mut has_outbound = false;
            if let SyncRoomBackend::Client(c) = &mut st.backend {
                if let Some(shift) = c.take_renumbered() {
                    st.text_history.renumber(&shift);
                    st.renumbered = Some(shift);
                }
                for ids in c.take_refused() {
                    st.text_history.forget(ids);
                }
                has_outbound = c.has_sync_outbound();
            }
            let dirty = st.backend.doc().has_dirty_slots();
            let wake = st.sync_versions_and_pick_wake(dirty);
            let outbound = has_outbound.then(|| st.outbound_cb()).flatten();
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
}

/// Applies a frame to a document that lives in the same process as its room.
fn in_process(
    backend: &mut SyncRoomBackend,
    frame: SyncFrame,
    now_ms: u64,
) -> Result<(), SyncError> {
    let SyncRoomBackend::InProcess(ip) = backend else {
        return Ok(());
    };
    if frame.room_id != ip.room_id {
        return Err(SyncError::RoomMismatch {
            expected: ip.room_id,
            actual: frame.room_id,
        });
    }
    if let SyncBody::People(update) = &frame.body {
        ip.people.follow(update);
        ip.claim_own_peer();
        return Ok(());
    }
    let completes = frame.completes(ip.doc.version_vector());
    let SyncBody::SyncDelta { room_epoch, delta } = frame.body else {
        return Ok(());
    };
    let expected = ip.doc.room_epoch();
    if expected != 0 && room_epoch != expected {
        return Err(SyncError::EpochMismatch {
            expected,
            actual: room_epoch,
        });
    }
    ip.doc
        .apply_delta_with_frontier(&delta, now_ms, completes)
        .map(|_| ())
}
