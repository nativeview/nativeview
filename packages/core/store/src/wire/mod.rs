//! `NV02`: closed, 4-byte-aligned, table-major wire for one committed frame.
//!
//! Used only where a frame crosses a process / `dlopen` / network / replay boundary; in-process
//! backends read `&NodeStore` + `&ChangeSet` directly.
//!
//! ```text
//! header  : magic "NV02" u32 | version u16 | flags u16 | frame u64 | op_count u32 | words u32
//! op      : head u32 (opcode u8 | table u8 | count_u16; 0xFFFF => u32 count word follows) | payload_words u32 | payload...
//! ```
//! Ops are emitted (and must be applied) in this order: `DeclareTables`, `CreateNodes`,
//! `DefineResources`, per table `Patch` / `SetStrings` / `Detach`, `SetChildren`, `RemoveNodes`,
//! `ReleaseResources`. The receiving store is a replica: node and resource ids are mirrored
//! exactly. Table slots are session-scoped: a sender declares each table key once per
//! [`WireEncoder`] session and refers to it by its wire slot afterwards.

pub(crate) mod budget;
mod decode;
mod encode;
#[cfg(feature = "devtools")]
mod graft;
mod tokens;

pub use decode::WireDecoder;
pub use encode::{encode_declare_table_entry, DeclareTableWire, WireEncoder};
#[cfg(feature = "devtools")]
pub use graft::SubtreeMirror;

/// `"NV02"` little-endian.
pub const MAGIC: u32 = u32::from_le_bytes(*b"NV02");
/// Current `NV02` wire format version (`3`).
pub const VERSION: u16 = 3;
/// Header size in words.
pub const HEADER_WORDS: usize = 6;

/// The closed opcode set.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, crate::ReprEnum)]
pub enum Op {
    /// Declares session-scoped wire table slots and descriptors.
    DeclareTables = 1,
    /// Removes nodes and their subtrees in postorder.
    RemoveNodes = 2,
    /// Allocates replica nodes at exact generational [`crate::NodeId`]s.
    CreateNodes = 3,
    /// Defines or updates deduplicated flat resources and child edges.
    DefineResources = 4,
    /// Releases previously defined resources whose refcounts reached zero.
    ReleaseResources = 5,
    /// Applies sparse word patches for one declared table across dirty nodes.
    Patch = 6,
    /// Detaches one declared table from a list of live nodes.
    Detach = 7,
    /// Sets UTF-8 string fields for one declared table across dirty nodes.
    SetStrings = 8,
    /// Replaces ordered child slices for modified parent nodes.
    SetChildren = 9,
    /// Synchronizes store-native [`crate::TokenTable`] palettes, scoped anchor bindings,
    /// per-node semantic color bindings, and single-frame transition suppression (`table` byte
    /// selects the sub-op).
    SyncTokens = 10,
}

/// `Op::SyncTokens` sub-op (`table` byte): root / scoped semantic color palettes.
pub(crate) const TOKEN_SUB_PALETTES: u8 = 0;
/// `Op::SyncTokens` sub-op (`table` byte): full live node -> scoped palette anchor map.
pub(crate) const TOKEN_SUB_NODE_SCOPES: u8 = 1;
/// `Op::SyncTokens` sub-op (`table` byte): per-node [`crate::SemanticColorBindings`] updates.
pub(crate) const TOKEN_SUB_BINDINGS: u8 = 2;
/// `Op::SyncTokens` sub-op (`table` byte): single-frame transition suppression flag.
pub(crate) const TOKEN_SUB_SUPPRESS_TRANSITIONS: u8 = 3;
/// Hard ceiling on replica scoped palette IDs accepted from `NV02` frames (DoS guard).
pub(crate) const MAX_WIRE_PALETTE_ID: u32 = 4096;

/// Decoding / apply failure. The replica must be discarded (or resynced) after an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    /// Header magic did not match [`MAGIC`] (`"NV02"`).
    BadMagic(u32),
    /// Header version did not match [`VERSION`].
    UnsupportedVersion(u16),
    /// Header contained unknown or unsupported flag bits.
    UnsupportedFlags(u16),
    /// Frame ended unexpectedly before the declared header or op payload completed.
    Truncated,
    /// Unconsumed trailing bytes remained after decoding all declared ops.
    TrailingBytes,
    /// Frame length or embedded payload was not 4-byte aligned.
    Misaligned,
    /// Encountered an unrecognized [`Op`] discriminant byte.
    UnknownOp(u8),
    /// Wire slot used before being declared.
    UndeclaredTable(u8),
    /// A declared key exists locally with another schema / words, or violates table invariants.
    SchemaMismatch {
        /// Canonical 64-bit table key whose declared schema did not match.
        key: u64,
    },
    /// Local table registry capacity was exceeded while declaring tables.
    TableRegistry,
    /// `Op::CreateNodes` targeted a node slot already occupied by a live node.
    NodeExists(u32),
    /// An op targeted a node ID that is dead or has a mismatched generation.
    DeadNode(u32),
    /// `Op::SetChildren` contained invalid, dead, duplicate, or cyclic child links.
    InvalidChildren,
    /// `Op::Patch` carried a dirty-word bitmask exceeding the table's word count.
    BadMask {
        /// Offending 32-bit dirty-word bitmask.
        mask: u32,
        /// Declared word count of the target table.
        words: u32,
    },
    /// A string payload or table name contained invalid UTF-8 bytes.
    InvalidUtf8,
    /// Resource definition failed validation (bounds, alignment, flags, missing child, or cycle).
    Resource {
        /// Offending raw [`crate::ResourceId`] value.
        id: u32,
        /// Resource kind key (`FlatResource::KIND`).
        kind: u64,
    },
    /// Session or frame slot-memory budget exceeded while decoding a wire frame.
    Budget,
    /// Transient OS memory reservation failed while decoding or pre-sizing a frame.
    Alloc,
    /// `Op::SyncTokens` payload failed validation (unknown sub-op, invalid palette ID, or invalid
    /// semantic color slot).
    InvalidTokens,
}

impl core::fmt::Display for WireError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "NV02: {self:?}")
    }
}

impl std::error::Error for WireError {}

/// Rounds `n` up to the next 4-byte boundary.
#[inline(always)]
pub const fn pad4(n: usize) -> usize {
    (n + 3) & !3
}

/// Checked version of [`pad4`], returning `None` on overflow.
#[inline(always)]
pub const fn pad4_checked(n: usize) -> Option<usize> {
    match n.checked_add(3) {
        Some(v) => Some(v & !3),
        None => None,
    }
}

#[cfg(test)]
mod resource_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod token_tests;
