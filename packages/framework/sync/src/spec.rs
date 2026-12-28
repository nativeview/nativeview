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

    /// What the room lets this client do.
    #[nv_hybrid_enum]
    pub enum RoomAccess {
        /// Reading and writing.
        ReadWrite = 0,
        /// Reading only: edits are refused and taken back.
        ReadOnly = 1,
    }

    /// Why a room does not take a client.
    #[nv_hybrid_enum]
    pub enum RefusalReason {
        /// The server allows no access.
        NoAccess = 0,
        /// The server took away the access the client had.
        AccessRevoked = 1,
        /// The peer identifier belongs to another person or is used by another connection.
        PeerIdTaken = 2,
        /// The room is full.
        RoomFull = 3,
        /// The server does not know the room.
        RoomNotFound = 4,
        /// Client and server speak different protocol versions.
        UnsupportedVersion = 5,
        /// Anything else; see the detail.
        Other = 6,
        /// Another connection uses the peer identifier, or the room was loaded anew. The client tries
        /// again by itself.
        Busy = 7,
    }

    /// Refusal of a client by its room.
    #[nv_hybrid_struct]
    pub struct RoomRefusal {
        /// Machine-readable reason.
        pub reason: RefusalReason,
        /// Diagnostic detail, not meant for users.
        pub detail: String,
    }

    /// Person behind a peer, as the server knows them. No client can claim to be somebody else.
    #[nv_hybrid_struct]
    pub struct SyncPerson {
        /// Stable identifier. Two people can have the same name, never the same identifier.
        pub id: String,
        /// Name to show.
        pub name: String,
        /// Address of a picture.
        pub image: Option<String>,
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

    /// Text of somebody else that the room lost.
    #[nv_hybrid_struct]
    pub struct SetAsideText {
        /// Key of the text it was in.
        pub key: String,
        /// Peer identifier of the author.
        pub author: u64,
        /// The words.
        pub text: String,
    }

    /// Ephemeral presence snapshot for a remote peer in a room.
    #[nv_hybrid_struct]
    pub struct PeerPresence {
        /// Peer identifier.
        pub peer_id: u64,
        /// Who this is, as the server knows it. Absent when it does not, or has not told yet.
        pub person: Option<SyncPerson>,
        /// Opaque application metadata bytes. The peer says this about itself: anyone can claim
        /// anything here.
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

    /// How a formatting mark expands when text is typed at its edges.
    #[nv_hybrid_enum]
    pub enum SyncMarkExpand {
        /// Neither edge grows (e.g. links, comments).
        None = 0,
        /// Grows when typing at the start edge.
        Before = 1,
        /// Grows when typing at the end edge (e.g. bold, italic).
        After = 2,
        /// Grows at both edges.
        Both = 3,
    }

    /// Which side of a character an anchor sticks to.
    #[nv_hybrid_enum]
    pub enum SyncAnchorBias {
        /// Sticks to the character before the offset.
        Before = 0,
        /// Sticks to the character after the offset.
        After = 1,
    }

    /// Stable position anchor inside a collaborative text that survives concurrent edits.
    #[nv_hybrid_struct]
    pub struct SyncTextAnchor {
        /// Author peer id of the anchored character (`0` for start/end sentinels).
        pub peer_id: u64,
        /// Sequence number of the anchored character (`0` for start/end sentinels).
        pub seq: u64,
        /// Edge side (`0` = start, `1` = before char, `2` = after char, `3` = end).
        pub side: u8,
    }

    /// Resolved byte offset of a [`SyncTextAnchor`] in the current visible text.
    #[nv_hybrid_struct]
    pub struct SyncAnchorPosition {
        /// UTF-8 byte offset in the current visible text.
        pub offset: u32,
        /// `true` when the anchored character was deleted.
        pub gone: bool,
    }

    /// Active formatting mark range in a collaborative text.
    #[nv_hybrid_struct]
    pub struct SyncTextMarkSpan {
        /// UTF-8 start byte offset.
        pub start: u32,
        /// UTF-8 end byte offset.
        pub end: u32,
        /// Application-defined mark kind identifier.
        pub kind: u16,
        /// Mark expansion rule.
        pub expand: SyncMarkExpand,
        /// Formatting mark value.
        pub value: SyncValue,
    }

    /// One atomic operation inside a [`SyncSpec::text_edit`] batch.
    #[nv_hybrid_tagged_enum]
    pub enum SyncTextOp {
        /// Insert UTF-8 `text` at byte offset `at`.
        Insert {
            /// UTF-8 byte offset.
            at: u32,
            /// Text to insert.
            text: String,
        },
        /// Delete byte range `start..end`.
        Delete {
            /// UTF-8 start byte offset.
            start: u32,
            /// UTF-8 end byte offset.
            end: u32,
        },
        /// Set or clear a formatting mark across `start..end`.
        Mark {
            /// UTF-8 start byte offset.
            start: u32,
            /// UTF-8 end byte offset.
            end: u32,
            /// Application-defined mark kind identifier.
            kind: u16,
            /// Edge expansion rule.
            expand: SyncMarkExpand,
            /// Mark value (omitting it clears the mark).
            value: Option<SyncValue>,
        },
    }

    /// Incremental range change reported by [`SyncSpec::text_changes_since`].
    #[nv_hybrid_tagged_enum]
    pub enum SyncTextChange {
        /// Text splice at byte offset `at`, replacing `removed` bytes with `inserted` bytes.
        Splice {
            /// UTF-8 byte offset before the splice.
            at: u32,
            /// Number of bytes removed.
            removed: u32,
            /// Number of bytes inserted.
            inserted: u32,
            /// `true` for edits made by this replica (including undo).
            local: bool,
        },
        /// Formatting marks changed across `start..end`.
        Format {
            /// UTF-8 start byte offset.
            start: u32,
            /// UTF-8 end byte offset.
            end: u32,
            /// `true` for edits made by this replica (including undo).
            local: bool,
        },
        /// Observer fell more than 256 changes behind; re-read full text with `text_read`.
        Reset,
    }

    /// Result of querying incremental range diffs on a collaborative text slot.
    #[nv_hybrid_struct]
    pub struct SyncTextDelta {
        /// New opaque revision token to pass into the next `text_changes_since` call.
        pub revision: u64,
        /// Ordered range changes since the caller's previous revision.
        pub changes: Vec<SyncTextChange>,
    }

    /// Offline-first CRDT multiplayer and ephemeral presence engine.
    #[nv_hybrid_module(name = "Sync", binding = "direct", impl = "rust")]
    pub trait SyncSpec {
        /// Creates a new offline-ready room instance for the given room name. It starts without local
        /// state and gets a peer identifier of its own.
        fn create_room(&self, room_name: String) -> Result<SyncRoomHandle, NvModStatus>;

        /// Returns the peer identifier of this room instance, the author of everything it writes.
        fn peer_id(&self, room: SyncRoomHandle) -> Result<u64, NvModStatus>;

        /// Closes and frees a room instance created by `create_room`.
        fn destroy_room(&self, room: SyncRoomHandle) -> Result<(), NvModStatus>;

        /// Returns the current connection lifecycle status of the room.
        fn status(&self, room: SyncRoomHandle) -> Result<RoomStatus, NvModStatus>;

        /// Returns why the room does not take this client while its status is `Refused`.
        fn refusal(&self, room: SyncRoomHandle) -> Result<Option<RoomRefusal>, NvModStatus>;

        /// Returns what the room lets this client do. The server can change it while connected.
        fn access(&self, room: SyncRoomHandle) -> Result<RoomAccess, NvModStatus>;

        /// Returns the person behind a peer, for example behind the `peer_id` of an operation, also
        /// when they left long ago.
        fn person(
            &self,
            room: SyncRoomHandle,
            peer_id: u64,
        ) -> Result<Option<SyncPerson>, NvModStatus>;

        /// Returns text of others the room does not have any more because its server went on from an
        /// older copy. It is not part of the document; show it to the user.
        fn set_aside(&self, room: SyncRoomHandle) -> Result<Vec<SetAsideText>, NvModStatus>;

        /// Offers what was set aside to the room, whose server decides. Returns `false` when there is
        /// nothing to offer or no connection.
        fn offer_set_aside(&self, room: SyncRoomHandle) -> Result<bool, NvModStatus>;

        /// Forgets what was set aside.
        fn drop_set_aside(&self, room: SyncRoomHandle) -> Result<(), NvModStatus>;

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
        fn get_lww(
            &self,
            room: SyncRoomHandle,
            key: String,
        ) -> Result<Option<SyncValue>, NvModStatus>;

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
        fn list_read(
            &self,
            room: SyncRoomHandle,
            key: String,
        ) -> Result<Vec<SyncListItem>, NvModStatus>;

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

        /// Applies a batch of collaborative text edits as one atomic unit and undo step.
        /// When `join` is `true`, merges with the previous undo step (e.g. continuous typing).
        /// Returns the new text revision token.
        fn text_edit(
            &self,
            room: SyncRoomHandle,
            key: String,
            ops: Vec<SyncTextOp>,
            join: bool,
            now_ms: u64,
        ) -> Result<u64, NvModStatus>;

        /// Reads the current visible UTF-8 text of a collaborative text slot (empty if absent).
        fn text_read(&self, room: SyncRoomHandle, key: String) -> Result<String, NvModStatus>;

        /// Reads active formatting marks overlapping `start..end` in a collaborative text slot.
        fn text_marks(
            &self,
            room: SyncRoomHandle,
            key: String,
            start: u32,
            end: u32,
        ) -> Result<Vec<SyncTextMarkSpan>, NvModStatus>;

        /// Returns incremental range diffs on a collaborative text slot since `since_revision`.
        fn text_changes_since(
            &self,
            room: SyncRoomHandle,
            key: String,
            since_revision: u64,
        ) -> Result<SyncTextDelta, NvModStatus>;

        /// Creates a stable anchor at UTF-8 byte `offset` with `bias` that survives concurrent edits.
        fn text_anchor(
            &self,
            room: SyncRoomHandle,
            key: String,
            offset: u32,
            bias: SyncAnchorBias,
        ) -> Result<SyncTextAnchor, NvModStatus>;

        /// Resolves a [`SyncTextAnchor`] back to its current UTF-8 byte offset and deletion flag.
        fn text_resolve_anchor(
            &self,
            room: SyncRoomHandle,
            key: String,
            anchor: SyncTextAnchor,
        ) -> Result<Option<SyncAnchorPosition>, NvModStatus>;

        /// Undoes the most recent local collaborative text step in the room.
        fn text_undo(&self, room: SyncRoomHandle, now_ms: u64) -> Result<bool, NvModStatus>;

        /// Redoes the most recently undone local collaborative text step in the room.
        fn text_redo(&self, room: SyncRoomHandle, now_ms: u64) -> Result<bool, NvModStatus>;

        /// Returns whether `text_undo` has a step to revert.
        fn text_can_undo(&self, room: SyncRoomHandle) -> Result<bool, NvModStatus>;

        /// Returns whether `text_redo` has a step to reapply.
        fn text_can_redo(&self, room: SyncRoomHandle) -> Result<bool, NvModStatus>;

        /// Updates the local peer cursor coordinates and marks presence ready to flush.
        fn set_cursor(&self, room: SyncRoomHandle, x: f32, y: f32) -> Result<(), NvModStatus>;

        /// Updates what the local peer says about itself and marks presence ready to flush. Others
        /// receive it unchecked; who the peer is, they learn from the server.
        fn set_presence_meta(&self, room: SyncRoomHandle, meta: Vec<u8>)
        -> Result<(), NvModStatus>;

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

        /// Polls the presence coalescer at `now_ms`, does what is due by then (such as joining a full
        /// room again), and returns an encoded binary presence frame when due.
        fn poll_presence_frame(
            &self,
            room: SyncRoomHandle,
            now_ms: u64,
        ) -> Result<Option<Vec<u8>>, NvModStatus>;

        /// Returns the count of currently open room handles.
        fn live_room_count(&self) -> u32;

        /// Emitted whenever synced CRDT state, room connection status, or access changes.
        #[event]
        fn doc_changed(&self, ev: RoomDirtyEvent);

        /// Emitted whenever remote peer presence, cursor positions, or people change.
        #[event]
        fn presence_changed(&self, room_id: u64, peers: Vec<PeerPresence>);

        /// Emitted when outbound sync or presence frames are ready to flush to a transport.
        #[event]
        fn outbound_ready(&self, room_id: u64, is_presence: bool);
    }
}

pub use ffi::*;
