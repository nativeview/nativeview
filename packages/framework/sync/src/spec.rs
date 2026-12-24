//! Declarative Hybrid FFI specification for `nativeview-sync`.
//!
//! Offline-first CRDT multiplayer rooms (Last-Write-Wins registers, ordered RGA lists,
//! PN-Counters), bounded ephemeral presence (cursors and metadata), binary wire frame exchange,
//! and push change events shared across Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "sync")]
pub mod ffi {
    /// Owned handle to a live local-first CRDT room instance.
    #[nv_hybrid_handle(close = "destroy_room")]
    pub struct SyncRoomHandle;

    /// Connection lifecycle state of a synced room.
    #[nv_hybrid_enum]
    pub enum RoomStatus {
        /// Offline; local optimistic writes remain enabled and queue for catch-up.
        Offline = 0,
        /// Joining the room and awaiting server acknowledgement.
        Connecting = 1,
        /// Catch-up delta synchronization is in progress.
        Syncing = 2,
        /// Joined and synchronized with the room.
        Connected = 3,
        /// The room does not take this client, for example because its version is too old. Local
        /// writes stay enabled.
        Refused = 4,
    }

    /// Typed value stored in a synced Last-Write-Wins register or ordered list element.
    #[nv_hybrid_tagged_enum]
    pub enum SyncValue {
        /// Empty null value.
        Null,
        /// Boolean scalar value.
        Bool(bool),
        /// Unsigned 32-bit integer value.
        Uint32(u32),
        /// Unsigned 64-bit integer value.
        Uint64(u64),
        /// Signed 64-bit integer value.
        Int64(i64),
        /// UTF-8 text string value.
        Text(String),
        /// Opaque binary payload (such as CBOR-encoded structured application data).
        Bytes(Vec<u8>),
    }

    /// Stable operation identifier assigned to a CRDT write.
    #[nv_hybrid_struct]
    pub struct SyncOpId {
        /// Peer identifier that originated the operation.
        pub peer_id: u64,
        /// Per-peer monotonic sequence number.
        pub seq: u64,
    }

    /// Visible element in a synced ordered RGA list.
    #[nv_hybrid_struct]
    pub struct SyncListItem {
        /// Stable operation identifier uniquely addressing this list element.
        pub op_id: SyncOpId,
        /// Stored element value.
        pub value: SyncValue,
    }

    /// Ephemeral presence snapshot for a remote peer in a room.
    #[nv_hybrid_struct]
    pub struct PeerPresence {
        /// Peer identifier.
        pub peer_id: u64,
        /// Opaque application metadata bytes attached to this peer.
        pub meta: Vec<u8>,
        /// Horizontal cursor coordinate, when advertised.
        pub cursor_x: Option<f32>,
        /// Vertical cursor coordinate, when advertised.
        pub cursor_y: Option<f32>,
        /// Timestamp in milliseconds when this peer was last seen.
        pub last_seen_ms: u64,
    }

    /// Document mutation notification emitted when synced CRDT keys or room status change.
    #[nv_hybrid_struct]
    pub struct RoomDirtyEvent {
        /// Raw room handle identifier.
        pub room_id: u64,
        /// Logical keys whose values changed during the mutation or ingested frame.
        pub changed_keys: Vec<String>,
        /// Current connection lifecycle status of the room.
        pub status: RoomStatus,
    }

    /// Offline-first CRDT multiplayer and ephemeral presence engine.
    #[nv_hybrid_module(name = "Sync", binding = "direct", impl = "rust")]
    pub trait SyncSpec {
        /// Creates a new offline-ready room instance for the given room name and peer identifier.
        fn create_room(&self, room_name: String, peer_id: u64) -> Result<SyncRoomHandle, NvModStatus>;

        /// Closes and frees a room instance created by `create_room`.
        fn destroy_room(&self, room: SyncRoomHandle) -> Result<(), NvModStatus>;

        /// Returns the current connection lifecycle status of the room.
        fn status(&self, room: SyncRoomHandle) -> Result<RoomStatus, NvModStatus>;

        /// Initiates a room join, queuing an outbound join frame and emitting `outbound_ready`.
        fn connect(&self, room: SyncRoomHandle) -> Result<(), NvModStatus>;

        /// Cleanly leaves the room, queuing a leave frame and clearing remote presence.
        fn disconnect(&self, room: SyncRoomHandle) -> Result<(), NvModStatus>;

        /// Writes a value into the Last-Write-Wins register for the given key using `now_ms` as the wall clock.
        fn set_lww(
            &self,
            room: SyncRoomHandle,
            key: String,
            value: SyncValue,
            now_ms: u64,
        ) -> Result<SyncOpId, NvModStatus>;

        /// Reads the current value of the Last-Write-Wins register for the given key, if present.
        fn get_lww(&self, room: SyncRoomHandle, key: String) -> Result<Option<SyncValue>, NvModStatus>;

        /// Appends a value to the ordered RGA list for the given key.
        fn list_push(
            &self,
            room: SyncRoomHandle,
            key: String,
            value: SyncValue,
        ) -> Result<SyncOpId, NvModStatus>;

        /// Tombstones the ordered RGA list element identified by `target`.
        fn list_delete(
            &self,
            room: SyncRoomHandle,
            key: String,
            target: SyncOpId,
        ) -> Result<SyncOpId, NvModStatus>;

        /// Reads all visible elements in the ordered RGA list for the given key.
        fn list_read(&self, room: SyncRoomHandle, key: String) -> Result<Vec<SyncListItem>, NvModStatus>;

        /// Increments the PN-Counter for the given key by `delta`.
        fn counter_increment(
            &self,
            room: SyncRoomHandle,
            key: String,
            delta: u64,
        ) -> Result<SyncOpId, NvModStatus>;

        /// Decrements the PN-Counter for the given key by `delta`.
        fn counter_decrement(
            &self,
            room: SyncRoomHandle,
            key: String,
            delta: u64,
        ) -> Result<SyncOpId, NvModStatus>;

        /// Reads the current signed total of the PN-Counter for the given key (zero when uninitialized).
        fn counter_value(&self, room: SyncRoomHandle, key: String) -> Result<i64, NvModStatus>;

        /// Updates the local peer cursor coordinates and marks presence ready to flush.
        fn set_cursor(&self, room: SyncRoomHandle, x: f32, y: f32) -> Result<(), NvModStatus>;

        /// Updates the local peer opaque presence metadata payload and marks presence ready to flush.
        fn set_presence_meta(&self, room: SyncRoomHandle, meta: Vec<u8>) -> Result<(), NvModStatus>;

        /// Returns active remote peer presence snapshots currently tracked in the room.
        fn peers(&self, room: SyncRoomHandle) -> Result<Vec<PeerPresence>, NvModStatus>;

        /// Encodes a full binary sync snapshot frame for the room's current CRDT state.
        fn export_snapshot(&self, room: SyncRoomHandle) -> Result<Vec<u8>, NvModStatus>;

        /// Ingests a binary sync frame received from a peer or server and emits change events.
        fn ingest_sync_frame(
            &self,
            room: SyncRoomHandle,
            bytes: Vec<u8>,
            now_ms: u64,
        ) -> Result<(), NvModStatus>;

        /// Ingests a binary presence frame received from a peer or server and emits presence events.
        fn ingest_presence_frame(
            &self,
            room: SyncRoomHandle,
            bytes: Vec<u8>,
            now_ms: u64,
        ) -> Result<u32, NvModStatus>;

        /// Pops the next encoded binary sync frame queued for outbound transport delivery, if any.
        fn pop_sync_outbound(&self, room: SyncRoomHandle) -> Result<Option<Vec<u8>>, NvModStatus>;

        /// Polls the presence coalescer at `now_ms` and returns an encoded binary presence frame when due.
        fn poll_presence_frame(
            &self,
            room: SyncRoomHandle,
            now_ms: u64,
        ) -> Result<Option<Vec<u8>>, NvModStatus>;

        /// Returns the count of currently open room handles.
        fn live_room_count(&self) -> u32;

        /// Emitted whenever synced CRDT state or room connection status changes.
        #[event]
        fn doc_changed(&self, ev: RoomDirtyEvent);

        /// Emitted whenever remote peer presence or cursor positions change.
        #[event]
        fn presence_changed(&self, room_id: u64, peers: Vec<PeerPresence>);

        /// Emitted when outbound sync or presence frames are ready to flush to a transport.
        #[event]
        fn outbound_ready(&self, room_id: u64, is_presence: bool);
    }
}

pub use ffi::*;
