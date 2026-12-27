//! Regression and adversarial edge-case suite covering every P0/P1/P2 review invariant:
//! - P0-1: Policy rejection causal frontier progression, empty-slot LWW non-fabrication,
//!   zero infinite `RgaInsert` re-send loops, and non-compensable op rollback/convergence
//! - P0-2: Out-of-order gap budget cap & `max_slots` cap fail-closed enforcement
//! - P1-1: Reserved peer ID (`server_peer_id` / `PeerId::SEED`) rejection & re-join cleanup
//! - P1-2: Control-lane protection under `outbox_cap = 1` & bounded `unjoined_outbox` ring
//! - P1-3: Atomic `SlotKindMismatch` validation & `handle_presence_bytes` pre-validation
//! - P1-4: Ghost cursor cleanup, stale post-`PeerLeft` filtering, `assigned_peer_id`, meta cap
//! - P1-6: `impl_sync_value_cbor!` hygiene without `nativeview_interop` import & with shadowed `Result`
//! - P2: Throttler leaving/short-buf guards, `room_epoch`, UTF-8 reject detail truncation,
//!   `rga_insert_after`, `gcounter_increment`, `PresenceFrame::to_wire_frame`, CBOR edge cases

use nativeview_sync::{
    AuthorityMode, CrdtRecord, CrdtValue, HlcTimestamp, MAX_PRESENCE_PAYLOAD_BYTES,
    MAX_REJECT_DETAIL_BYTES, MAX_SYNC_CBOR_COLLECTION_LEN, MAX_SYNC_CBOR_ITEMS,
    MAX_UNJOINED_OUTBOX, ManualSyncRandom, MemorySyncHub, NvCrdtDelta, OpId, OutboundChannel,
    PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerId, PeerPrincipal, PeerRole, PresenceEntryHeader,
    PresenceEntryRef, PresenceFrame, PresenceFrameHeader, PresenceIngestOutcome, PresenceOp,
    PresenceTable, PresenceThrottler, Room, RoomConfig, RoomId, RoomPolicy, RoomStatus, SessionId,
    StateKey, SyncBody, SyncClient, SyncDoc, SyncError, SyncFrame, SyncRejectReason, SyncValue,
    VersionVector, encode_single_presence_into, validate_cbor_slice,
};

mod macro_hygiene_shadowed {
    #[allow(dead_code)]
    type Result<T> = core::option::Option<T>;

    #[derive(Debug, Clone, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
    #[cbor(map)]
    pub struct HygienicBlock {
        #[n(0)]
        pub id: u32,
        #[n(1)]
        pub label: String,
    }

    nativeview_sync::impl_sync_value_cbor!(HygienicBlock);
}

#[test]
fn p1_6_impl_sync_value_cbor_macro_hygiene_with_shadowed_result() {
    let val = macro_hygiene_shadowed::HygienicBlock {
        id: 7,
        label: "hygienic".into(),
    };
    let encoded = val.to_crdt_value().expect("encode hygienic block");
    let decoded =
        macro_hygiene_shadowed::HygienicBlock::from_crdt_value(&encoded).expect("decode block");
    assert_eq!(decoded, val);
}

mod p1_sync_edge_cases;
mod policy_and_caps;
mod presence_and_cbor;
mod round2;
mod round3;
