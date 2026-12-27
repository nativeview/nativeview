//! Strictly bounded Tier-2 binary wire codecs (`SyncFrame` and `PresenceFrame`) built on
//! `nativeview-codec` and carried inside `NvWireFrame` v2 (`StateSync` & `Presence` channels).

pub mod frame;
mod frame_codec;
mod people;
pub mod presence_frame;
mod reason;

pub use frame::{
    AuthorityMode, MAX_REJECT_DETAIL_BYTES, PeerRole, SYNC_FLAG_AUTHORITATIVE_OVERRIDE,
    SYNC_FLAG_FULL_SNAPSHOT, SYNC_FLAG_HAS_PROOFS, SYNC_FLAG_PEER_RETIRED,
    SYNC_FLAG_TAKEOVER_ADOPTED, SYNC_FLAGS_KNOWN_MASK, SYNC_FRAME_HEADER_LEN, SYNC_FRAME_VERSION,
    SyncBody, SyncFrame, SyncFrameHeader, SyncOp,
};
pub use frame_codec::SnapshotReassembler;
pub use people::{MAX_PEOPLE, MAX_PEOPLE_PEERS};
pub(crate) use people::{decode_people, encode_people};
pub use presence_frame::{
    MAX_PRESENCE_ENTRIES, MAX_PRESENCE_FRAME_BYTES, MAX_PRESENCE_PAYLOAD_BYTES,
    PRESENCE_ENTRY_HEADER_LEN, PRESENCE_FLAG_HAS_CURSOR, PRESENCE_FLAG_HAS_META,
    PRESENCE_FLAG_LEAVING, PRESENCE_FLAGS_KNOWN_MASK, PRESENCE_FRAME_VERSION, PRESENCE_HEADER_LEN,
    PRESENCE_SINGLE_UPDATE_BUF_LEN, PresenceEntriesIter, PresenceEntry, PresenceEntryHeader,
    PresenceEntryRef, PresenceFrame, PresenceFrameHeader, PresenceFrameView, PresenceOp,
    encode_presence_frame_into, encode_single_presence_into,
};
pub use reason::SyncRejectReason;
