//! Sans-I/O unified Server-Driven UI (SDUI) and multiplayer room engine for
//! Native View Engine.
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Overview
//!
//! `nativeview-sync` is the portable protocol and state core shared across
//! native desktop/mobile clients, `wasm32-unknown-unknown` browsers,
//! `wasm32-wasip2` edge hosts, and authoritative servers. It has zero async
//! runtime, UI, or browser dependencies.
//!
//! Rooms combine convergent CRDT state in [`SyncDoc`] (64-byte cache-line
//! aligned hot metadata paired with cold CRDT payloads) with hard-bounded,
//! zero-allocation ephemeral presence in [`PresenceTable`]. Both travel over
//! strictly bounded binary wire codecs ([`SyncFrame`] and [`PresenceFrame`])
//! compatible with `nativeview-wire-core` reliable streams and RFC 9221 QUIC
//! datagrams.
//!
//! Most applications interact with this layer via `nativeview-sync-view`
//! (`RoomProvider`, `use_synced_state`, `use_presence`), `nativeview-sync-web`
//! (`BrowserSyncClient`), `nativeview-sync-server` (`SyncWireServer`,
//! `RoomRegistry`), or the top-level `nativeview` umbrella crate.
//!
//! Texts that several people edit at once live in slots of their own
//! ([`SyncTextKey`], [`TextCommand`]): typing merges by character, observers
//! read changes as ranges, and a refused edit is taken back without touching
//! what was typed around it.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_sync::{
//!     MemorySyncHub, RoomConfig, RoomId, SyncClient, SyncKey,
//!     SystemSyncRandom,
//! };
//!
//! const TITLE: SyncKey<String> = SyncKey::of("doc.title");
//!
//! let room_id = RoomId::of("design-review");
//! let mut hub = MemorySyncHub::new(RoomConfig::new(room_id));
//!
//! let alice = hub.add_client(SyncClient::new(room_id, &SystemSyncRandom).unwrap());
//! let bob = hub.add_client(SyncClient::new(room_id, &SystemSyncRandom).unwrap());
//! hub.pump_until_idle(1_000, 8).unwrap();
//!
//! hub.client_mut(alice)
//!     .unwrap()
//!     .set_lww(TITLE.state_key(), &"Launch Plan".to_owned(), 1_010)
//!     .unwrap();
//! hub.pump_until_idle(1_020, 8).unwrap();
//!
//! let bob_title = hub.client(bob).unwrap().doc().read_lww_str(TITLE.state_key());
//! assert_eq!(bob_title, Some("Launch Plan"));
//! ```
//!
//! ## Key Types & Architecture
//!
//! - **Typed Handles & Values**: Compile-time `XXH64` keys ([`RoomId`],
//!   [`StateKey`], [`SyncKey`], [`SyncListKey`], [`SyncCounterKey`],
//!   [`SyncKeyScope`]) and primitive or bounded-CBOR [`SyncValue`]
//!   encoding ([`CborSync`], [`impl_sync_value_cbor!`]).
//! - **CRDT Document**: [`SyncDoc`] stores LWW registers, RGA ordered lists,
//!   OR-Sets, and PN/G-Counters with CSPRNG-seeded lookup maps and O(changed)
//!   dirty-slot draining.
//! - **Bounded Presence**: [`PresenceTable`], [`PresenceThrottler`], and
//!   [`PresenceTickScratch`] pack 20–30 Hz cursor and metadata updates into
//!   MTU-bounded (`<= 1,180 B`) frames with zero steady-state allocations.
//! - **People**: the server says which [`Person`] is behind a [`PeerId`], and the room keeps it for
//!   good ([`People`]), so everyone can name the author of any piece of text.
//!   [`Room::recheck_access`] changes or ends access while people are connected.
//! - **Room & Client State Machines**: [`Room`] enforces [`RoomPolicy`],
//!   [`AuthorityMode`], HLC drift bounds, and per-peer outbox caps;
//!   [`SyncClient`] provides local-first optimistic writes and rollback;
//!   [`RoomHandle`] wraps either in a zero-polling runtime shared by UI hooks.
//! - **Wire Codecs & Testing**: [`SyncFrame`], [`PresenceFrame`],
//!   [`PresenceFrameView`], [`ManualSyncClock`], and fault-injecting
//!   [`MemorySyncHub`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;
#[cfg(feature = "cdylib")]
mod cdylib_exports;
pub mod client;
pub mod clock;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod direct;
pub mod doc;
pub mod error;
pub mod handles;
pub mod hub;
pub mod people;
pub mod presence;
pub mod random;
pub mod room;
pub mod runtime;
pub mod value;
pub mod wire;

pub use presence::state as presence_state;

pub use client::{MAX_UNIT_BYTES, OrphanedText, RejectedOp, RoomStatus, SyncClient};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use clock::SystemSyncClock;
pub use clock::{ManualSyncClock, SyncClock, default_sync_clock};
#[cfg(feature = "devtools")]
pub use devtools::{
    SYNC_DEVTOOLS_PLUGIN_ID, SyncDevToolsLog, SyncDevToolsTarget, SyncLogEntry, SyncLogKind,
    register_sync_devtools_plugin, sync_devtools_plugin, sync_devtools_plugin_with_log,
};
pub use direct::DirectSyncEngine;
pub use doc::{
    DEFAULT_MAX_OUT_OF_ORDER_GAPS_PER_PEER, DEFAULT_MAX_SYNC_SLOTS, DocCompactionStats,
    HARD_MAX_SYNC_SLOTS, SLOT_FLAG_HAS_VALUE, SLOT_FLAG_IN_DIRTY_QUEUE, SLOT_FLAG_SCOPED_KEY,
    SyncDoc, SyncSlotData,
    SyncSlotKind, SyncSlotMeta, SyncSlotPayload, SyncedTextChange, TextCommand, TextRevision,
    TextSlot, TextUpdate,
};
pub use error::SyncError;
pub use handles::{
    MaybeSend, MaybeSync, ORSET_KEY_SEED, ROOM_ID_SEED, RoomId, STATE_KEY_SEED,
    SeededKeyBuildHasher, SeededKeyHasher, SessionId, Shared, StateKey, SyncCounterKey, SyncKey,
    SyncKeyScope, SyncListKey, SyncSlotId, SyncTextKey,
};
pub use hub::{MemorySyncHub, NetworkFaults};
pub use nativeview_crdt::{
    CrdtRecord, CrdtValue, History, HlcClock, HlcTimestamp, NvCrdtDelta, OpId, PeerId, Say, Step,
    Unit, Unsay, VersionVector,
};
pub use nativeview_crdt::{says, text};
pub use people::{
    Connection, MAX_IDLE_PEERS_PER_PERSON, MAX_PERSON_ID_BYTES, MAX_PERSON_IMAGE_BYTES,
    MAX_PERSON_NAME_BYTES, PeerOwner, People, PeopleUpdate, Person, PersonId, PersonRecord,
};
pub use presence::{
    DEFAULT_MAX_PRESENCE_PEERS, DEFAULT_PRESENCE_HEARTBEAT_MS, DEFAULT_PRESENCE_INTERVAL_MS,
    DEFAULT_PRESENCE_TTL_MS, HARD_MAX_PRESENCE_PEERS, PresenceIngestOutcome, PresenceSlotMeta,
    PresenceTable, PresenceThrottler, PresenceTickScratch, SyncedSelection, decode_presence_meta,
    encode_presence_meta_into, seq_is_newer,
};
pub use presence_state::{PeerCursor, PeerMeta, PeerPresence, PresentPerson};
#[cfg(not(target_arch = "wasm32"))]
pub use random::SystemSyncRandom;
pub use random::{ManualSyncRandom, SyncRandom};
pub use room::{
    AllowAllPolicy, DEFAULT_MAX_CLOCK_DRIFT_MS, DEFAULT_MAX_FRAME_WORK_UNITS,
    DEFAULT_MAX_SNAPSHOT_BYTES, DEFAULT_PER_PEER_OUTBOX_CAP, DEFAULT_SNAPSHOT_CHUNK_BYTES,
    MAX_PER_PEER_CONTROL_QUEUE, MAX_PER_PEER_PRESENCE_QUEUE, MAX_UNJOINED_OUTBOX, OfferProof,
    OpProof, OutboundChannel, OutboundPacket, PeerPrincipal, RESERVED_SERVER_NODE_PEER_MIN,
    RESERVED_SERVER_PEER_MIN, RefusedRecord, Room, RoomConfig, RoomPolicy, RoomStorage, SaveMark,
    SavedRoom, is_reserved_server_peer,
};
#[cfg(not(target_arch = "wasm32"))]
pub use runtime::service as runtime_service;
#[cfg(not(target_arch = "wasm32"))]
pub use runtime::service::{
    SyncRuntimeServiceHandle, SyncRuntimeServiceOps, register_sync_direct_service,
    sync_runtime_service, unregister_sync_direct_service, wire_to_direct_sync_service,
};
pub use runtime::{
    DirtyUiSnapshot, OutboundWakeCb, OutboundWakeKind, RoomHandle, SyncListItem, SyncRoomRuntime,
    SyncRuntime, TextEditor, UiWakeCb,
};
pub use value::{
    CborSync, MAX_SYNC_CBOR_BYTES, MAX_SYNC_CBOR_COLLECTION_LEN, MAX_SYNC_CBOR_DEPTH,
    MAX_SYNC_CBOR_ITEMS, SyncValue, decode_cbor_bounded, decode_cbor_crdt_value,
    encode_cbor_crdt_value, validate_cbor_slice,
};
pub use wire::{
    AuthorityMode, MAX_PEOPLE, MAX_PEOPLE_PEERS, MAX_PRESENCE_ENTRIES, MAX_PRESENCE_FRAME_BYTES,
    MAX_PRESENCE_PAYLOAD_BYTES, MAX_REJECT_DETAIL_BYTES, PRESENCE_ENTRY_HEADER_LEN,
    PRESENCE_FLAG_HAS_CURSOR, PRESENCE_FLAG_HAS_META, PRESENCE_FLAG_LEAVING,
    PRESENCE_FLAGS_KNOWN_MASK, PRESENCE_FRAME_VERSION, PRESENCE_HEADER_LEN,
    PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerRole, PresenceEntriesIter, PresenceEntry,
    PresenceEntryHeader, PresenceEntryRef, PresenceFrame, PresenceFrameHeader, PresenceFrameView,
    PresenceOp, SYNC_FLAG_AUTHORITATIVE_OVERRIDE, SYNC_FLAG_FULL_SNAPSHOT, SYNC_FLAG_HAS_PROOFS,
    SYNC_FLAG_PEER_RETIRED, SYNC_FLAG_TAKEOVER_ADOPTED, SYNC_FLAGS_KNOWN_MASK,
    SYNC_FRAME_HEADER_LEN, SYNC_FRAME_VERSION,
    SyncBody, SyncFrame,
    SyncFrameHeader, SyncOp, SyncRejectReason, encode_presence_frame_into,
    encode_single_presence_into,
};

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;
}
