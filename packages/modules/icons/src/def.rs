//! Zero-cost static [`IconDef`] handle, [`IconFlags`], and [`ResolvedIcon`].

use nativeview_hash::Key64;
use nativeview_svg::SvgPicture;

/// Per-icon rendering metadata flags stored in [`IconDef`] and `NVIP` index entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct IconFlags(pub u32);

impl IconFlags {
    /// Default monochrome non-directional icon.
    pub const NONE: Self = Self(0);
    /// Mirror horizontally under RTL layouts (`Svg::mirror_directional`).
    pub const MIRROR_RTL: Self = Self(1 << 0);
    /// Icon carries fixed authored colors (e.g., multicolor brand or emoji icon).
    pub const MULTICOLOR: Self = Self(1 << 1);
    /// Mask of every defined flag bit.
    pub const ALL_MASK: u32 = Self::MIRROR_RTL.0 | Self::MULTICOLOR.0;

    /// Returns `true` if all flag bits in `other` are set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the bitwise union of `self` and `other`.
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `true` if [`Self::MIRROR_RTL`] is set.
    #[inline]
    pub const fn mirror_rtl(self) -> bool {
        (self.0 & Self::MIRROR_RTL.0) != 0
    }

    /// Returns `true` if [`Self::MULTICOLOR`] is set.
    #[inline]
    pub const fn multicolor(self) -> bool {
        (self.0 & Self::MULTICOLOR.0) != 0
    }

    /// Returns `true` if no undefined flag bits are set.
    #[inline]
    pub const fn is_valid(self) -> bool {
        (self.0 & !Self::ALL_MASK) == 0
    }
}

impl From<u32> for IconFlags {
    #[inline]
    fn from(bits: u32) -> Self {
        Self(bits)
    }
}

impl From<IconFlags> for u32 {
    #[inline]
    fn from(flags: IconFlags) -> Self {
        flags.0
    }
}

/// Compile-time baked, zero-cost icon definition (`Copy`, zero heap allocation, zero runtime
/// validation or hashing).
///
/// Typically constructed by `nativeview_icons_macros::icon!("lucide:search")` as a `const` item.
#[derive(Debug, Clone, Copy)]
pub struct IconDef {
    name: &'static str,
    picture: &'static SvgPicture,
    flags: IconFlags,
}

impl IconDef {
    /// Creates a compile-time `IconDef` borrowing a `const` [`SvgPicture`].
    #[inline]
    pub const fn new(name: &'static str, picture: &'static SvgPicture, flags: IconFlags) -> Self {
        Self {
            name,
            picture,
            flags,
        }
    }

    /// Full canonical `"<prefix>:<name>"` identifier.
    #[inline]
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// Canonical `Key64` (`const fn xxh64`) of [`Self::name`].
    #[inline]
    pub const fn key(self) -> Key64 {
        Key64::of(self.name)
    }

    /// Borrows the pre-validated static [`SvgPicture`] with zero runtime cost.
    #[inline]
    pub const fn picture(self) -> &'static SvgPicture {
        self.picture
    }

    /// Clones the underlying static [`SvgPicture`] (4-word bitwise copy, zero heap allocations).
    #[inline]
    pub fn to_picture(self) -> SvgPicture {
        self.picture.clone()
    }

    /// Icon metadata flags (`MIRROR_RTL`, `MULTICOLOR`).
    #[inline]
    pub const fn flags(self) -> IconFlags {
        self.flags
    }

    /// Whether this icon defaults to horizontal mirroring in RTL layouts.
    #[inline]
    pub const fn mirror_rtl(self) -> bool {
        self.flags.mirror_rtl()
    }

    /// Whether this icon uses fixed multicolor paints.
    #[inline]
    pub const fn multicolor(self) -> bool {
        self.flags.multicolor()
    }

    /// Converts into a [`ResolvedIcon`] with zero heap allocations.
    #[inline]
    pub fn resolve(self) -> ResolvedIcon {
        ResolvedIcon {
            picture: self.picture.clone(),
            flags: self.flags,
        }
    }
}

impl PartialEq for IconDef {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.flags == other.flags
            && (core::ptr::eq(self.picture, other.picture) || self.picture == other.picture)
    }
}

impl Eq for IconDef {}

/// A resolved icon ready to bind onto an `nv.svg` node (`Svg::picture` + `Svg::mirror_directional`).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedIcon {
    /// Decoded or static vector picture payload.
    pub picture: SvgPicture,
    /// Per-icon rendering metadata flags (RTL mirroring, multicolor).
    pub flags: IconFlags,
}

impl ResolvedIcon {
    /// Creates a resolved icon from `picture` and `flags`.
    #[inline]
    pub const fn new(picture: SvgPicture, flags: IconFlags) -> Self {
        Self { picture, flags }
    }

    /// Returns `true` if this icon should be mirrored horizontally in RTL layouts.
    #[inline]
    pub const fn mirror_rtl(&self) -> bool {
        self.flags.mirror_rtl()
    }
}

impl From<IconDef> for ResolvedIcon {
    #[inline]
    fn from(def: IconDef) -> Self {
        def.resolve()
    }
}
