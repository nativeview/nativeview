//! Strongly typed `#[repr(transparent)]` ABI handles and scalar unit newtypes shared across
//! `nativeview-abi`, `nativeview-store`, `nativeview-engine`, `nativeview-interop`, backends, modules, and C/foreign hosts.
//!
//! Every handle has the exact size, alignment, and register calling convention of its underlying
//! primitive (`u8`/`u16`/`u32`/`i32`/`u64`) while preventing accidental mixing of domain spaces
//! (`NodeId` vs `SurfaceId` vs `NodeIndex` vs `FrameId` vs `DurationUs`) at compile time.

use core::fmt;
use core::mem::{align_of, size_of};
use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

use nativeview_abi_macros::NvAbi;
use nativeview_codec::{ByteReader, ByteSink, CodecError, NvCodec, NvDecode, NvEncode};

/// Dense slot index into `NodeStore`'s node table (`0` is reserved for null).
///
/// Distinct from [`NodeId`] (`index:24 | generation:8`) so internal slot-index lists cannot be
/// accidentally mixed with generational `NodeId`s at compile time.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct NodeIndex(pub u32);

impl NodeIndex {
    /// Null sentinel slot index (`0`).
    pub const NULL: Self = Self(0);
    /// Reserved root node slot index (`1`).
    pub const ROOT: Self = Self(1);

    /// Returns the slot index as `usize` for slice indexing.
    #[inline(always)]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }

    /// Returns the raw `u32` slot index.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl fmt::Display for NodeIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Shared generational handle (`index: 24 | generation: 8`) implementation sealing the canonical
/// null invariant (`x.is_null() <=> x == Self::NULL`) across constructors, `NvCodec`, and `serde`.
macro_rules! impl_generational_handle {
    ($name:ident, $label:literal, $root_doc:literal) => {
        impl $name {
            /// Canonical null handle (`0`).
            pub const NULL: Self = Self(0);
            #[doc = $root_doc]
            pub const ROOT: Self = Self(1);
            /// Number of low bits occupied by the slot index (`24`).
            pub const INDEX_BITS: u32 = 24;
            /// Maximum representable 24-bit slot index (`(1 << 24) - 1`).
            pub const MAX_INDEX: u32 = (1 << Self::INDEX_BITS) - 1;

            /// Constructs a handle from a 24-bit slot index and 8-bit generation.
            ///
            /// Debug-asserts `index <= MAX_INDEX`. Both index `0` and out-of-range indices
            /// (`> MAX_INDEX`) canonicalize to [`Self::NULL`] in release builds (never wrapping
            /// to a live slot such as [`Self::ROOT`]); for explicit validation use
            /// [`Self::try_new`] or [`Self::from_raw`].
            #[inline(always)]
            pub const fn new(index: u32, generation: u8) -> Self {
                debug_assert!(
                    index <= Self::MAX_INDEX,
                    concat!(stringify!($name), " index exceeds 24-bit MAX_INDEX")
                );
                if index == 0 || index > Self::MAX_INDEX {
                    Self::NULL
                } else {
                    Self(((generation as u32) << Self::INDEX_BITS) | index)
                }
            }

            /// Fallible constructor rejecting null index `0` and any index `> MAX_INDEX`.
            #[inline(always)]
            pub const fn try_new(index: u32, generation: u8) -> Option<Self> {
                if index == 0 || index > Self::MAX_INDEX {
                    None
                } else {
                    Some(Self(((generation as u32) << Self::INDEX_BITS) | index))
                }
            }

            /// Decodes a raw `u32` at FFI/wire ingress, rejecting any handle whose 24-bit index is `0`
            /// (both `0` and non-zero generations paired with index `0`).
            #[inline(always)]
            pub const fn from_raw(raw: u32) -> Option<Self> {
                if (raw & Self::MAX_INDEX) == 0 {
                    None
                } else {
                    Some(Self(raw))
                }
            }

            /// Decodes a nullable raw `u32` at FFI/wire ingress, canonicalizing any index-`0` value
            /// to [`Self::NULL`].
            #[inline(always)]
            pub const fn from_raw_or_null(raw: u32) -> Self {
                if (raw & Self::MAX_INDEX) == 0 {
                    Self::NULL
                } else {
                    Self(raw)
                }
            }

            /// Extracts the 24-bit slot index as `usize`.
            #[inline(always)]
            pub const fn index(self) -> usize {
                (self.0 & Self::MAX_INDEX) as usize
            }

            /// Extracts the 24-bit slot index as `u32`.
            #[inline(always)]
            pub const fn index_u32(self) -> u32 {
                self.0 & Self::MAX_INDEX
            }

            /// Extracts the 8-bit generation counter.
            #[inline(always)]
            pub const fn generation(self) -> u8 {
                (self.0 >> Self::INDEX_BITS) as u8
            }

            /// Returns `true` when the 24-bit slot index is `0`.
            #[inline(always)]
            pub const fn is_null(self) -> bool {
                self.index_u32() == 0
            }

            /// Returns the packed raw `u32` bit representation (`index:24 | generation:8`).
            #[inline(always)]
            pub const fn raw(self) -> u32 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                if self.is_null() {
                    f.write_str(concat!($label, "(null)"))
                } else {
                    write!(f, concat!($label, "({},{})"), self.index_u32(), self.generation())
                }
            }
        }

        impl NvEncode for $name {
            #[inline]
            fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
                w.put_u32(self.0)
            }
        }

        impl NvDecode for $name {
            const MIN_ENCODED_BYTES: usize = 4;

            #[inline]
            fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
                Ok(Self::from_raw_or_null(r.read_u32()?))
            }
        }

        #[cfg(feature = "serde")]
        impl serde::Serialize for $name {
            #[inline]
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                self.0.serialize(serializer)
            }
        }

        #[cfg(feature = "serde")]
        impl<'de> serde::Deserialize<'de> for $name {
            #[inline]
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                u32::deserialize(deserializer).map(Self::from_raw_or_null)
            }
        }
    };
}

/// Generational node identity: `index: 24 | generation: 8`. Raw `0` is [`NodeId::NULL`].
///
/// Indices are recycled only at frame boundaries; the 8-bit generation catches stale IDs across
/// frames without hash maps or heap allocations.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvAbi)]
#[nativeview_abi(name = "NvNodeId")]
pub struct NodeId(u32);

impl_generational_handle!(
    NodeId,
    "node",
    "Reserved root node of every surface (index `1`, generation `0`)."
);

impl NodeId {
    /// Constructs a [`NodeId`] from a typed [`NodeIndex`] and 8-bit generation.
    #[inline(always)]
    pub const fn from_index(index: NodeIndex, generation: u8) -> Self {
        Self::new(index.0, generation)
    }

    /// Extracts the typed [`NodeIndex`] slot component.
    #[inline(always)]
    pub const fn node_index(self) -> NodeIndex {
        NodeIndex(self.0 & Self::MAX_INDEX)
    }
}

nativeview_abi_macros::abi_consts! {
    pub(crate) const ID_ABI_CONSTS;

    /// Reserved root node ID for every surface (`NodeId::ROOT`).
    #[nativeview_abi(name = "NV_ROOT_NODE_ID")]
    pub const ROOT_NODE_ID: NodeId = NodeId::ROOT;
}

/// Generational surface identity: `index: 24 | generation: 8`. Raw `0` is [`SurfaceId::NULL`].
///
/// `SurfaceId` is `#[repr(transparent)]` over a plain `u32` (never `NonZeroU32`), so zero-initialized
/// `extern "C"` POD structs never trigger UB; FFI/wire ingress reads canonicalize any index-`0`
/// bit pattern to [`SurfaceId::NULL`] via [`Self::from_raw_or_null`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvAbi)]
#[nativeview_abi(name = "NvSurfaceId")]
pub struct SurfaceId(u32);

impl_generational_handle!(
    SurfaceId,
    "surface",
    "Conventional first surface (index `1`, generation `0`)."
);

macro_rules! impl_scalar_zero_display {
    ($name:ident, $inner:ty) => {
        impl $name {
            /// Zero value (`0`).
            pub const ZERO: Self = Self(0);
            /// Returns the underlying primitive value.
            #[inline(always)]
            pub const fn raw(self) -> $inner {
                self.0
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

macro_rules! impl_scalar_len {
    ($name:ident, $inner:ty) => {
        impl $name {
            /// Zero value (`0`).
            pub const ZERO: Self = Self(0);
            /// Returns the underlying primitive value.
            #[inline(always)]
            pub const fn raw(self) -> $inner {
                self.0
            }
            /// Returns the value widened to `usize` for slice indexing.
            #[inline(always)]
            pub const fn as_usize(self) -> usize {
                self.0 as usize
            }
        }
    };
}

/// Monotonic 64-bit frame identifier.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvFrameId")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct FrameId(pub u64);

impl_scalar_zero_display!(FrameId, u64);

impl FrameId {
    /// Advances to the next non-zero frame identifier, skipping `0` on `u64::MAX` wrap-around.
    #[inline(always)]
    pub const fn next(self) -> Self {
        let next = self.0.wrapping_add(1);
        Self(if next == 0 { 1 } else { next })
    }
}

/// Monotonic timestamp in microseconds.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvTimestampUs")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct TimestampUs(pub u64);
impl_scalar_zero_display!(TimestampUs, u64);

/// Elapsed duration in microseconds.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvDurationUs")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DurationUs(pub u64);
impl_scalar_zero_display!(DurationUs, u64);

/// Elapsed duration in milliseconds.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvDurationMs")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct DurationMs(pub u32);
impl_scalar_zero_display!(DurationMs, u32);

/// Unix timestamp in milliseconds.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct TimestampMs(pub u64);
impl_scalar_zero_display!(TimestampMs, u64);

/// Table-scoped event discriminant (`0..32`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvEventId")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct EventId(pub u32);

impl EventId {
    /// Returns the raw `u32` event discriminant.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the event discriminant as `usize`.
    #[inline(always)]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for EventId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Typed bitflags on a uniform 64-byte `NvEvent` (modifiers, pointer buttons, capture, IME).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvEventFlags")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct EventFlags(pub u32);

impl EventFlags {
    /// Empty event flags (`0`).
    pub const EMPTY: Self = Self(0);

    /// Returns the raw `u32` bitmask.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns `true` when every bit set in `other` is also set in `self`.
    #[inline(always)]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `true` when at least one bit in `other` is set in `self`.
    #[inline(always)]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Returns the bitwise OR of `self` and `other`.
    #[inline(always)]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns the bitwise AND of `self` and `other`.
    #[inline(always)]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

impl BitOr for EventFlags {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for EventFlags {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for EventFlags {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for EventFlags {
    #[inline(always)]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

/// Byte offset inside a flat arena or event batch byte buffer.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvArenaOffset")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct ArenaOffset(pub u32);
impl_scalar_len!(ArenaOffset, u32);

/// 32-bit byte length across ABI headers and arenas (never element counts).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvByteLen")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct ByteLen(pub u32);
impl_scalar_len!(ByteLen, u32);

/// Compact 16-bit byte length inside fixed-stride 64-byte scene records.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct ShortLen(pub u16);
impl_scalar_len!(ShortLen, u16);

/// Realizing table slot index on a published node row (`0..128`), or [`PrimarySlot::NONE`]
/// (`0xFF`) for a plain container node.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct PrimarySlot(pub u8);

impl PrimarySlot {
    /// Sentinel value (`0xFF`) indicating a plain container with no realizing leaf slot.
    pub const NONE: Self = Self(0xFF);

    /// Returns the raw `u8` slot discriminant (`0xFF` when none).
    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns `true` when this node has no realizing primary slot (`self == Self::NONE`).
    #[inline(always)]
    pub const fn is_none(self) -> bool {
        self.0 == 0xFF
    }

    /// Returns `Some(slot)` for realizing leaves, or `None` for plain containers.
    #[inline(always)]
    pub const fn slot(self) -> Option<u8> {
        if self.0 == 0xFF {
            None
        } else {
            Some(self.0)
        }
    }
}

impl Default for PrimarySlot {
    #[inline(always)]
    fn default() -> Self {
        Self::NONE
    }
}

/// Stacking z-index layer order.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct ZIndex(pub i32);

impl ZIndex {
    /// Default z-index (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `i32` z-index.
    #[inline(always)]
    pub const fn raw(self) -> i32 {
        self.0
    }
}

/// Modular C ABI interface identifier passed to `nv_get_interface`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, NvCodec, NvAbi)]
#[nativeview_abi(name = "NvInterfaceId")]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct InterfaceId(pub u32);

impl InterfaceId {
    /// Returns the raw `u32` interface identifier.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

pub use nativeview_hash::{NV_HYBRID_INTERFACE_ID_BASE, NV_HYBRID_INTERFACE_ID_MASK};

/// Computes the deterministic hybrid [`InterfaceId`] (`>= 0x1000_0000`) for a spec `(kind, name)`.
#[inline]
pub const fn compute_hybrid_interface_id(kind: &str, name: &str) -> InterfaceId {
    InterfaceId(nativeview_hash::hybrid_interface_id_raw(kind, name))
}

/// Computes the deterministic hybrid module [`InterfaceId`] (`>= 0x1000_0000`) for `name`.
#[inline]
pub const fn hybrid_module_interface_id(name: &str) -> InterfaceId {
    compute_hybrid_interface_id("module", name)
}

impl fmt::Display for InterfaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::UpperHex for InterfaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::UpperHex::fmt(&self.0, f)
    }
}

const _: () = {
    assert!(size_of::<NodeIndex>() == 4 && align_of::<NodeIndex>() == align_of::<u32>());
    assert!(size_of::<DurationMs>() == 4 && align_of::<DurationMs>() == align_of::<u32>());
    assert!(size_of::<TimestampMs>() == 8 && align_of::<TimestampMs>() == align_of::<u64>());
    assert!(size_of::<ShortLen>() == 2 && align_of::<ShortLen>() == align_of::<u16>());
    assert!(size_of::<PrimarySlot>() == 1 && align_of::<PrimarySlot>() == align_of::<u8>());
    assert!(size_of::<ZIndex>() == 4 && align_of::<ZIndex>() == align_of::<i32>());
};

#[cfg(test)]
#[path = "id_tests.rs"]
mod tests;
