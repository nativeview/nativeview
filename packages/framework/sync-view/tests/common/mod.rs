//! Moves frames between [`RoomHandle`]s and an in-memory room.

#![allow(dead_code, reason = "no test file uses all of it")]

use core::task::Waker;

use nativeview_sync::{
    MemorySyncHub, RoomPolicy, SessionId, SyncFrame, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};
use nativeview_sync_view::RoomHandle;
use nativeview_view::ReactiveSurface;

fn sync_room_to_hub<P: RoomPolicy>(
    hub: &mut MemorySyncHub<P>,
    sid: SessionId,
    room: &RoomHandle,
    now_ms: u64,
) {
    while let Some(frame) = room.pop_sync_outbound() {
        let bytes = frame.encode_bytes().expect("encode outbound");
        let decoded = SyncFrame::decode(&bytes, hub.room().config().max_delta_bytes)
            .expect("decode outbound");
        let _ = hub.room_mut().handle_sync_frame(sid, decoded, now_ms);
    }
    let mut pbuf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    if let Ok(Some(n)) = room.poll_presence_into(now_ms, &mut pbuf) {
        let _ = hub.room_mut().handle_presence_bytes(sid, &pbuf[..n], now_ms);
    }
}

/// Exchanges everything pending between `rooms` and the hub.
pub fn deliver_hub_to_rooms<P: RoomPolicy>(
    hub: &mut MemorySyncHub<P>,
    peers: &[(SessionId, &RoomHandle)],
    now_ms: u64,
) {
    let mut scratch = nativeview_sync::PresenceTickScratch::with_capacity(16);
    let _ = hub.room_mut().flush_presence_tick(now_ms, &mut scratch);

    for _ in 0..8 {
        for &(sid, room) in peers {
            sync_room_to_hub(hub, sid, room, now_ms);
        }
        let mut out = Vec::new();
        let n = hub.room_mut().drain_all_outbound(&mut out);
        if n == 0 {
            break;
        }
        let max_delta = hub.room().config().max_delta_bytes;
        for (sid, pkt) in out {
            let Some(&(_, room)) = peers.iter().find(|&&(s, _)| s == sid) else {
                continue;
            };
            match pkt.channel {
                nativeview_sync::OutboundChannel::ReliableSync => {
                    let frame = SyncFrame::decode(&pkt.payload, max_delta).expect("decode sync");
                    room.ingest_sync_frame(frame, now_ms).expect("ingest sync");
                }
                nativeview_sync::OutboundChannel::ReliablePresence
                | nativeview_sync::OutboundChannel::PresenceDatagram => {
                    let _ = room
                        .ingest_presence_bytes(&pkt.payload, now_ms)
                        .expect("ingest presence");
                }
            }
        }
    }
}

/// Runs the surface until it has nothing left to do.
pub fn pump_surface(surface: &mut ReactiveSurface, frame: &mut u64) {
    let noop = Waker::noop();
    for _ in 0..8 {
        let ready = surface.poll_work(noop);
        *frame += 1;
        let _ = surface.reconcile(nativeview_abi::FrameId(*frame));
        if !ready && !surface.has_dirty_work() {
            break;
        }
    }
}
