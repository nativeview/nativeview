//! Sans-I/O unified SDUI & multiplayer room engine (`nativeview-sync`).
//!
//! Provides data-oriented CRDT state storage ([`SyncDoc`]), hard-bounded zero-allocation
//! ephemeral presence ([`PresenceTable`], [`PresenceThrottler`]), strictly bounded Tier-2
//! binary wire codecs ([`SyncFrame`], [`PresenceFrame`]), authoritative room orchestration
//! ([`Room`], [`RoomPolicy`], [`AuthorityMode`]), local-first [`SyncClient`], and deterministic
//! fault-injecting [`MemorySyncHub`] — portable across native, `wasm32-unknown-unknown`, and
//! `wasm32-wasip2` with zero async/runtime, UI, browser, or `serde_json` dependencies.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod client;
pub mod clock;
pub mod doc;
pub mod error;
pub mod handles;
pub mod hub;
pub mod presence;
pub mod room;
pub mod runtime;
pub mod value;
pub mod wire;

pub use presence::state as presence_state;

pub use client::{RejectedOp, RoomStatus, SyncClient};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use clock::SystemSyncClock;
pub use clock::{default_sync_clock, ManualSyncClock, SyncClock};
pub use doc::{
    record_op_id, SyncDoc, SyncSlotData, SyncSlotKind, SyncSlotMeta, SyncSlotPayload,
    DEFAULT_MAX_OUT_OF_ORDER_GAPS_PER_PEER, DEFAULT_MAX_SYNC_SLOTS, HARD_MAX_SYNC_SLOTS,
    SLOT_FLAG_HAS_VALUE, SLOT_FLAG_IN_DIRTY_QUEUE, SLOT_FLAG_SCOPED_KEY,
};
pub use error::SyncError;
pub use handles::{
    MaybeSend, MaybeSync, RoomId, SeededKeyBuildHasher, SeededKeyHasher, SessionId, Shared,
    StateKey, SyncCounterKey, SyncKey, SyncKeyScope, SyncListKey, SyncSlotId, ORSET_KEY_SEED,
    ROOM_ID_SEED, STATE_KEY_SEED,
};
pub use hub::{MemorySyncHub, NetworkFaults};
pub use nativeview_interop::crdt::{
    CrdtRecord, CrdtValue, HlcClock, HlcTimestamp, NvCrdtDelta, OpId, PeerId, VersionVector,
};
pub use presence::{
    decode_presence_meta, encode_presence_meta_into, seq_is_newer, PresenceIngestOutcome,
    PresenceSlotMeta, PresenceTable, PresenceThrottler, PresenceTickScratch,
    DEFAULT_MAX_PRESENCE_PEERS, DEFAULT_PRESENCE_HEARTBEAT_MS, DEFAULT_PRESENCE_INTERVAL_MS,
    DEFAULT_PRESENCE_TTL_MS, HARD_MAX_PRESENCE_PEERS,
};
pub use presence_state::{PeerCursor, PeerMeta, PeerPresence};
pub use room::{
    is_reserved_server_peer, AllowAllPolicy, OutboundChannel, OutboundPacket, PeerPrincipal, Room,
    RoomConfig, RoomPolicy, DEFAULT_MAX_CLOCK_DRIFT_MS, DEFAULT_PER_PEER_OUTBOX_CAP,
    MAX_PER_PEER_CONTROL_QUEUE, MAX_PER_PEER_PRESENCE_QUEUE, MAX_UNJOINED_OUTBOX,
    RESERVED_SERVER_PEER_MIN,
};
pub use runtime::{
    DirtyUiSnapshot, OutboundWakeCb, OutboundWakeKind, RoomHandle, SyncListItem, SyncRoomRuntime,
    SyncRuntime, UiWakeCb,
};
pub use value::{
    decode_cbor_bounded, decode_cbor_crdt_value, encode_cbor_crdt_value, validate_cbor_slice,
    CborSync, SyncValue, MAX_SYNC_CBOR_BYTES, MAX_SYNC_CBOR_COLLECTION_LEN, MAX_SYNC_CBOR_DEPTH,
    MAX_SYNC_CBOR_ITEMS,
};
pub use wire::{
    encode_presence_frame_into, encode_single_presence_into, AuthorityMode, PeerRole,
    PresenceEntriesIter, PresenceEntry, PresenceEntryHeader, PresenceEntryRef, PresenceFrame,
    PresenceFrameHeader, PresenceFrameView, PresenceOp, SyncBody, SyncFrame, SyncFrameHeader,
    SyncOp, SyncRejectReason, MAX_JOIN_TOKEN_BYTES, MAX_JOIN_VV_ENTRIES, MAX_PRESENCE_ENTRIES,
    MAX_PRESENCE_FRAME_BYTES, MAX_PRESENCE_PAYLOAD_BYTES, MAX_REJECT_DETAIL_BYTES,
    PRESENCE_ENTRY_HEADER_LEN, PRESENCE_FLAGS_KNOWN_MASK, PRESENCE_FLAG_HAS_CURSOR,
    PRESENCE_FLAG_HAS_META, PRESENCE_FLAG_LEAVING, PRESENCE_FRAME_VERSION, PRESENCE_HEADER_LEN,
    PRESENCE_SINGLE_UPDATE_BUF_LEN, SYNC_FLAGS_KNOWN_MASK, SYNC_FLAG_AUTHORITATIVE_OVERRIDE,
    SYNC_FLAG_FULL_SNAPSHOT, SYNC_FRAME_HEADER_LEN, SYNC_FRAME_VERSION,
};
