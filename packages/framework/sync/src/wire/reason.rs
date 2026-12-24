//! Why a room refuses a client or something it sent.

use nativeview_codec::NvCodec;

/// Typed rejection cause carried in `SyncReject`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum SyncRejectReason {
    /// Caller lacks permission to join or perform the requested mutation.
    Unauthorized = 1,
    /// Record payload or slot kind violated the room's schema.
    InvalidSchema = 2,
    /// Room has reached its configured `max_peers` limit.
    RoomFull = 3,
    /// Peer exceeded room mutation or frame rate limits.
    RateLimited = 4,
    /// Business-rule conflict rejected under `AuthorityMode::ServerValidated`.
    ConflictRejected = 5,
    /// Record HLC physical timestamp exceeded allowed server clock drift.
    ClockDriftExceeded = 6,
    /// Target room does not exist on the server.
    RoomNotFound = 7,
    /// The other side speaks another protocol version ([`crate::SYNC_FRAME_VERSION`]).
    UnsupportedVersion = 8,
    /// The server took away the access this client had. Always about the whole client.
    AccessRevoked = 9,
    /// The [`nativeview_crdt::PeerId`] belongs to another person, or another connection uses it now. Always about the
    /// whole client. With another peer id the client can join.
    PeerIdTaken = 10,
    /// The room does not know this session, for example because the server loaded the room anew.
    /// The client joins again at once.
    NotJoined = 11,
    /// Another connection uses the [`nativeview_crdt::PeerId`] and nobody can tell whether it is the same person.
    /// It ends by itself when the server notices that it broke off.
    PeerIdBusy = 12,
}

impl SyncRejectReason {
    /// Whether this ends a membership, instead of refusing a single frame or operation.
    pub(crate) const fn ends_membership(self) -> bool {
        matches!(
            self,
            Self::AccessRevoked | Self::PeerIdTaken | Self::NotJoined
        )
    }

    /// Whether the same join can succeed a little later. The client then tries again by itself.
    pub const fn is_temporary(self) -> bool {
        matches!(
            self,
            Self::RoomFull | Self::RoomNotFound | Self::NotJoined | Self::PeerIdBusy
        )
    }
}
