//! Unit and multi-node sans-I/O integration tests for the `NVSB` v1 room broker, `MemoryRoomBroker`,
//! and `RoomRegistry` broker bridge:
//!
//! 1. Binary `NVSB` v1 codec round-trip (stack-buffered & heap-spilled), `RoomBrokerHeader` decode,
//!    and strict malformed/truncated/oversized/reserved-flags/trailing-bytes/non-empty-resync rejection.
//! 2. 3-node `MemoryRoomBroker` CRDT convergence (`LWW`, `RGA`, `OR-Set`, `PN-Counter`), presence &
//!    `PeerLeft`, UI `MetaOnly` vs `Full` isolation, strict zero echo loops, partition resync, RAII
//!    `Drop` detach, and `> 8` subscriber overflow path.
//! 3. Disjoint CSPRNG-prefixed `UiRoomSubscription::host_peer` IDs across nodes + `commit_host_records`.
//! 4. Superseded `RoomBrokerBridgeGuard` re-attach race safety (`attachment_id` verification).
//! 5. Skipped / policy-rejected ops on Node 1 never stalling Node 2 with `OutOfOrderGapLimitExceeded`.
//! 6. Stale remote `PeerLeft` protection, non-regressing delayed `BatchSnapshot` seq, local-only TTL
//!    expiry `PresenceLeave`, same-room re-join `old_peer` leave, and `PRESENCE_FLAG_LEAVING` kind.
//! 7. Multi-room isolation, unknown `room_id`, and corrupted / mismatched-`room_id` inner payloads.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_codec::CodecError;
use nativeview_crdt::{CrdtRecord, CrdtValue, PeerId};
use nativeview_sync::{
    PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerPrincipal, PeerRole, PresenceEntryRef, PresenceOp,
    RESERVED_SERVER_NODE_PEER_MIN, RESERVED_SERVER_PEER_MIN, RoomConfig, RoomId, RoomPolicy,
    SessionId, SyncBody, SyncCounterKey, SyncFrame, SyncKey, SyncListKey, SyncRejectReason,
    encode_single_presence_into, is_reserved_server_peer,
};
use nativeview_sync_server::{
    MAX_ROOM_BROKER_FRAME_BYTES, MAX_ROOM_BROKER_PAYLOAD_BYTES, MemoryRoomBroker,
    PresenceSubscription, ROOM_BROKER_HEADER_LEN, ROOM_BROKER_MAGIC, ROOM_BROKER_STACK_BUF_LEN,
    ROOM_BROKER_VERSION, RoomBroker, RoomBrokerCodecError, RoomBrokerHeader, RoomBrokerKind,
    RoomBrokerNotification, RoomBrokerPacketView, RoomRegistry, RoomUiEvent,
    SyncPresenceTickScratch, encode_room_packet, encode_room_packet_into, with_encoded_room_packet,
};

const TITLE_KEY: SyncKey<String> = SyncKey::of("broker.title");
const KEY_A: SyncKey<String> = SyncKey::of("broker.part_a");
const KEY_B: SyncKey<String> = SyncKey::of("broker.part_b");
const ITEMS_KEY: SyncListKey<String> = SyncListKey::of("broker.items");
const CLICKS_KEY: SyncCounterKey = SyncCounterKey::of("broker.clicks");
const TAGS_NS: u16 = 42;

fn join_local_peer<P: RoomPolicy + Send + 'static>(
    registry: &RoomRegistry<P>,
    room_id: RoomId,
    sid: SessionId,
    peer_id: PeerId,
    ts: u64,
) {
    let join = SyncFrame::new(
        room_id,
        SyncBody::JoinRoom {
            last_seq: 0,
            room_epoch: 0,
            accept_less: false,
            peer_id,
            role: PeerRole::CrdtPeer,
            version_vector: Default::default(),
        },
    )
    .encode_bytes()
    .expect("encode join");
    let mut outbound = Vec::new();
    registry
        .handle_sync_frame_bytes(sid, &join, ts, &mut outbound)
        .expect("join local peer");
}

fn encode_presence_update(
    room_id: RoomId,
    peer_id: PeerId,
    seq: u32,
    cursor: Option<(f32, f32)>,
    leaving: bool,
    meta: &[u8],
    ts: u64,
) -> Vec<u8> {
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let entry = PresenceEntryRef::new(peer_id, seq, cursor, leaving, meta).expect("entry");
    let len =
        encode_single_presence_into(room_id, PresenceOp::Update, ts as u32, entry, &mut stack)
            .expect("encode presence");
    stack[..len].to_vec()
}

mod codec_and_mesh;
mod lifecycle_and_isolation;
