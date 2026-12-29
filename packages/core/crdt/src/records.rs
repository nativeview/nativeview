//! Typed CRDT wire error, value, and operation record types carried inside [`super::wire::NvCrdtDelta`].

use std::fmt;

use nativeview_codec::CodecError;

use super::hlc::{HlcTimestamp, OpId, PeerId};
use super::says::{Say, Unsay};
use super::text::{IdSpan, TextOp};

/// Typed decoding/encoding errors for `NvCrdtDelta` binary frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrdtWireError {
    /// Input buffer ended before the expected number of bytes could be read.
    Truncated {
        /// Minimum byte count required.
        expected: usize,
        /// Actual byte count remaining.
        actual: usize,
    },
    /// Leading 8-byte header magic did not match `NV_CRDT\0`.
    InvalidMagic([u8; 8]),
    /// Wire format version is not supported by this decoder.
    UnsupportedVersion(u16),
    /// Trailing `XXH64` integrity checksum did not match the payload.
    ChecksumMismatch {
        /// Checksum encoded in the frame footer.
        expected: u64,
        /// Checksum computed over the frame bytes.
        actual: u64,
    },
    /// Record carried an unrecognized operation discriminant byte.
    UnknownOpTag(u8),
    /// Value payload carried an unrecognized [`CrdtValue`] discriminant byte.
    UnknownValueTag(u8),
    /// A UTF-8 string field contained invalid byte sequences.
    InvalidUtf8,
    /// A frame, collection, or field size exceeded the safety limit.
    LimitExceeded {
        /// Name of the bounded metric (`wire_bytes`, `records`, `version_vector`, etc.).
        kind: &'static str,
        /// Observed size or element count.
        count: usize,
        /// Configured upper limit.
        max: usize,
    },
    /// Unconsumed trailing bytes remained after decoding a frame or record.
    TrailingBytes(usize),
    /// Frame payload violated a structural or semantic invariant.
    InvalidPayload(&'static str),
}

impl From<CodecError> for CrdtWireError {
    #[inline]
    fn from(err: CodecError) -> Self {
        match err {
            CodecError::Truncated { needed, remaining } => Self::Truncated {
                expected: needed,
                actual: remaining,
            },
            CodecError::InvalidUtf8 => Self::InvalidUtf8,
            CodecError::TrailingBytes(n) => Self::TrailingBytes(n),
            CodecError::BadBool(_) => Self::InvalidPayload("boolean byte must be 0 or 1"),
            CodecError::LenOverflow { len, max } => Self::LimitExceeded {
                kind: "field_bytes",
                count: len,
                max,
            },
            CodecError::DepthExceeded { max } => Self::LimitExceeded {
                kind: "nesting_depth",
                count: max.saturating_add(1),
                max,
            },
            CodecError::BadMagic
            | CodecError::BadVersion(_)
            | CodecError::BadEnum { .. }
            | CodecError::NonZeroReserved(_) => Self::InvalidPayload("corrupt CRDT wire field"),
        }
    }
}

impl fmt::Display for CrdtWireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { expected, actual } => {
                write!(f, "NvCrdtDelta truncated: need {expected}B, have {actual}B")
            }
            Self::InvalidMagic(m) => write!(f, "NvCrdtDelta invalid magic: {m:02x?}"),
            Self::UnsupportedVersion(v) => write!(f, "NvCrdtDelta unsupported version: {v}"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "NvCrdtDelta XXH64 checksum mismatch: expected {expected:#018x}, got {actual:#018x}"
                )
            }
            Self::UnknownOpTag(t) => write!(f, "NvCrdtDelta unknown op tag: {t}"),
            Self::UnknownValueTag(t) => write!(f, "NvCrdtDelta unknown value tag: {t}"),
            Self::InvalidUtf8 => write!(f, "NvCrdtDelta invalid UTF-8"),
            Self::LimitExceeded { kind, count, max } => {
                write!(f, "NvCrdtDelta limit exceeded ({kind}): {count} > {max}")
            }
            Self::TrailingBytes(n) => write!(f, "NvCrdtDelta trailing bytes: {n}"),
            Self::InvalidPayload(msg) => write!(f, "NvCrdtDelta invalid payload: {msg}"),
        }
    }
}

impl std::error::Error for CrdtWireError {}

/// Binary-encoded primitive payload for LWW registers and RGA list elements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrdtValue {
    /// Empty unit / tombstone value.
    Unit,
    /// Boolean scalar value.
    Bool(bool),
    /// Unsigned 32-bit integer value.
    U32(u32),
    /// Unsigned 64-bit integer value.
    U64(u64),
    /// Signed 64-bit integer value.
    I64(i64),
    /// UTF-8 text string value.
    Utf8(String),
    /// Opaque binary byte vector.
    Bytes(Vec<u8>),
}

impl CrdtValue {
    /// Heap bytes held by this value.
    #[inline]
    pub fn heap_bytes(&self) -> usize {
        match self {
            Self::Utf8(s) => s.len(),
            Self::Bytes(b) => b.len(),
            Self::Unit | Self::Bool(_) | Self::U32(_) | Self::U64(_) | Self::I64(_) => 0,
        }
    }
}

/// Tagged CRDT delta operation record inside an [`super::wire::NvCrdtDelta`] packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrdtRecord {
    /// Sets a Last-Write-Wins register field identified by `(namespace, entity_id, field_id)`.
    LwwSet {
        /// Logical table or document namespace ID.
        namespace: u16,
        /// Entity identifier within `namespace`.
        entity_id: u64,
        /// Field identifier on the entity.
        field_id: u16,
        /// Unique operation ID of this write.
        op_id: OpId,
        /// Hybrid Logical Clock timestamp ordering concurrent writes.
        timestamp: HlcTimestamp,
        /// New register value.
        value: CrdtValue,
    },
    /// Monotonically raises a peer's slot in a grow-only counter (`GCounter`).
    GCounterSet {
        /// Logical namespace ID.
        namespace: u16,
        /// Counter entity identifier.
        entity_id: u64,
        /// Peer whose slot is updated.
        peer: PeerId,
        /// Operation ID associated with this update.
        op_id: OpId,
        /// Monotonic cumulative count for `peer`.
        count: u64,
    },
    /// Monotonically raises a peer's `(pos, neg)` slots in a `PnCounter`.
    PnCounterSet {
        /// Logical namespace ID.
        namespace: u16,
        /// Counter entity identifier.
        entity_id: u64,
        /// Peer whose slots are updated.
        peer: PeerId,
        /// Operation ID associated with this update.
        op_id: OpId,
        /// Monotonic cumulative positive count for `peer`.
        pos: u64,
        /// Monotonic cumulative negative count for `peer`.
        neg: u64,
    },
    /// Adds a `u64` key to an Observed-Remove Set tagged with `op_id`.
    OrSetAddU64 {
        /// Logical namespace ID.
        namespace: u16,
        /// Numeric set element key.
        key: u64,
        /// Unique add-tag operation ID.
        op_id: OpId,
    },
    /// Tombstones a previously added OR-Set tag.
    OrSetRemove {
        /// Logical namespace ID.
        namespace: u16,
        /// Add-tag operation ID being removed.
        removed_tag: OpId,
        /// Operation ID of the removal event.
        remove_op: OpId,
    },
    /// Inserts an element into an `RgaList` immediately after `after_id`.
    RgaInsert {
        /// Logical namespace ID.
        namespace: u16,
        /// List entity identifier.
        list_id: u64,
        /// Unique operation ID of the inserted element.
        id: OpId,
        /// Anchor element ID (`None` = list head).
        after_id: Option<OpId>,
        /// Element payload value.
        value: CrdtValue,
    },
    /// Tombstones an existing element in an `RgaList`.
    RgaDelete {
        /// Logical namespace ID.
        namespace: u16,
        /// List entity identifier.
        list_id: u64,
        /// Element operation ID to delete.
        target_id: OpId,
        /// Operation ID of the deletion event.
        remove_op: OpId,
    },
    /// Adds a UTF-8 string key to an Observed-Remove Set tagged with `op_id`.
    OrSetAddString {
        /// Logical namespace ID.
        namespace: u16,
        /// UTF-8 set element key.
        key: String,
        /// Unique add-tag operation ID.
        op_id: OpId,
    },
    /// Inserts, deletes, or formats characters of a [`crate::TextSeq`].
    Text {
        /// Logical namespace ID.
        namespace: u16,
        /// Text entity identifier.
        text_id: u64,
        /// The operation.
        op: TextOp,
    },
    /// Place of a list element whose insert was refused. It is never visible. Accepted elements
    /// hang below it, so everybody needs to know where it stood.
    RgaRefused {
        /// Logical namespace ID.
        namespace: u16,
        /// List entity identifier.
        list_id: u64,
        /// Operation ID of the refused insert.
        id: OpId,
        /// Anchor element ID (`None` = list head).
        after_id: Option<OpId>,
    },
    /// Says whether deletes, formatting, and entries of lists are in effect ([`crate::says`]).
    Say(Say),
    /// Takes an own [`Self::Say`] back, or lets it count again.
    Unsay(Unsay),
    /// Operations the sender does not pass on, because they were refused or had no effect. The
    /// receiver counts them as seen, so its version vector has no gap.
    Skipped {
        /// Their ids.
        ids: IdSpan,
    },
}

impl CrdtRecord {
    /// Ids this record takes from its author's sequence. Text takes one per character, everything
    /// else exactly one.
    pub fn op_ids(&self) -> IdSpan {
        match self {
            Self::LwwSet { op_id, .. }
            | Self::GCounterSet { op_id, .. }
            | Self::PnCounterSet { op_id, .. }
            | Self::OrSetAddU64 { op_id, .. }
            | Self::OrSetAddString { op_id, .. } => IdSpan::new(*op_id, 1),
            Self::OrSetRemove { remove_op, .. } | Self::RgaDelete { remove_op, .. } => {
                IdSpan::new(*remove_op, 1)
            }
            Self::RgaInsert { id, .. } | Self::RgaRefused { id, .. } => IdSpan::new(*id, 1),
            Self::Text { op, .. } => op.op_ids(),
            Self::Say(say) => IdSpan::new(say.op, 1),
            Self::Unsay(unsay) => IdSpan::new(unsay.op, 1),
            Self::Skipped { ids } => *ids,
        }
    }

    /// Bytes held by its text, values, and lists.
    pub fn heap_bytes(&self) -> usize {
        match self {
            Self::LwwSet { value, .. } | Self::RgaInsert { value, .. } => value.heap_bytes(),
            Self::OrSetAddString { key, .. } => key.len(),
            Self::Text { op, .. } => op.heap_bytes(),
            Self::Say(say) => say.heap_bytes(),
            _ => 0,
        }
    }
}

/// Operations of one author that count together or not at all: what one user action did to any
/// number of slots.
///
/// Whoever judges them gives one verdict, and a refusal takes all of them back. Records in a unit
/// have consecutive ids. Some may be missing, because later ones of the same author replaced them
/// before they were sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Unit {
    /// All its ids.
    pub ids: IdSpan,
    /// When `true`, operations in this unit (deletes, formatting, list entries) have no effect
    /// until a statement says `On`.
    pub proposed: bool,
}

impl Unit {
    /// Creates a normal unit whose operations take effect immediately.
    #[inline]
    pub const fn new(ids: IdSpan) -> Self {
        Self {
            ids,
            proposed: false,
        }
    }

    /// Creates a proposed unit whose operations have no effect until a statement says `On`.
    #[inline]
    pub const fn proposed(ids: IdSpan) -> Self {
        Self {
            ids,
            proposed: true,
        }
    }

    /// Whether this unit comes before `other` in a list of them.
    pub(crate) fn is_before(&self, other: &Self) -> bool {
        let (last, first) = (self.ids.last(), other.ids.id);
        (last.peer.0, last.seq) < (first.peer.0, first.seq)
    }
}
