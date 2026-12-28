//! Zero-cost static [`AnimatedIconDef`] handle, [`AnimatedIconFlags`], and
//! [`ResolvedAnimatedIcon`].

use nativeview_hash::Key64;
use nativeview_lottie::{
    compute_lottie_resource_hash, validate_lottie_words, BakedLottieWords, LottieAsset,
    LottieAssetView,
};

/// Per-icon metadata flags stored in [`AnimatedIconDef`] and `NVAP` v1 index entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct AnimatedIconFlags(pub u32);

impl AnimatedIconFlags {
    /// Default monochrome non-directional animated icon.
    pub const NONE: Self = Self(0);
    /// Mirror horizontally under RTL layouts (`LOTTIE_FLAG_MIRROR_DIRECTIONAL`).
    pub const MIRROR_RTL: Self = Self(1 << 0);
    /// Icon carries authored multicolor paints.
    pub const MULTICOLOR: Self = Self(1 << 1);
    /// Asset exposes Lottie 2.0 property `slots` (`slot_count > 0`).
    pub const HAS_SLOTS: Self = Self(1 << 2);
    /// Asset exposes stateful markers (`"active"`, `"select"`, `"deselect"`, `"reverse"`) or
    /// reversible toggle choreography.
    pub const STATEFUL: Self = Self(1 << 3);
    /// Mask of every defined flag bit.
    pub const ALL_MASK: u32 =
        Self::MIRROR_RTL.0 | Self::MULTICOLOR.0 | Self::HAS_SLOTS.0 | Self::STATEFUL.0;

    /// Returns `true` if all flag bits in `other` are set in `self`.
    #[inline]
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the bitwise union of `self` and `other`.
    #[inline]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `true` if [`Self::MIRROR_RTL`] is set.
    #[inline]
    #[must_use]
    pub const fn mirror_rtl(self) -> bool {
        (self.0 & Self::MIRROR_RTL.0) != 0
    }

    /// Returns `true` if [`Self::MULTICOLOR`] is set.
    #[inline]
    #[must_use]
    pub const fn multicolor(self) -> bool {
        (self.0 & Self::MULTICOLOR.0) != 0
    }
}

impl From<u32> for AnimatedIconFlags {
    #[inline]
    fn from(bits: u32) -> Self {
        Self(bits)
    }
}

impl From<AnimatedIconFlags> for u32 {
    #[inline]
    fn from(flags: AnimatedIconFlags) -> Self {
        flags.0
    }
}

impl AnimatedIconFlags {

    /// Returns `true` if [`Self::HAS_SLOTS`] is set.
    #[inline]
    #[must_use]
    pub const fn has_slots(self) -> bool {
        (self.0 & Self::HAS_SLOTS.0) != 0
    }

    /// Returns `true` if [`Self::STATEFUL`] is set.
    #[inline]
    #[must_use]
    pub const fn stateful(self) -> bool {
        (self.0 & Self::STATEFUL.0) != 0
    }

    /// Returns `true` if no undefined flag bits are set.
    #[inline]
    #[must_use]
    pub const fn is_valid(self) -> bool {
        (self.0 & !Self::ALL_MASK) == 0
    }
}

/// Compile-time baked, zero-cost animated icon definition (`Copy`, zero heap allocation, zero
/// runtime JSON parsing, hashing, or validation).
///
/// Typically constructed by `nativeview_animated_icons_macros::animated_icon!("signature:heart")`
/// as a `const` item.
#[derive(Debug, Clone, Copy)]
pub struct AnimatedIconDef {
    name: &'static str,
    baked: BakedLottieWords,
    flags: AnimatedIconFlags,
}

impl AnimatedIconDef {
    /// Creates a compile-time `AnimatedIconDef` from host-validated [`BakedLottieWords`].
    #[inline]
    #[must_use]
    pub const fn from_baked_words(
        name: &'static str,
        baked: BakedLottieWords,
        flags: AnimatedIconFlags,
    ) -> Self {
        Self { name, baked, flags }
    }

    /// Validates a `'static` `nv.res.lottie` (`NVLT` v2) word slice and constructs an
    /// [`AnimatedIconDef`] with zero heap allocations. Returns `None` if validation fails.
    #[must_use]
    pub fn from_static_words(
        name: &'static str,
        words: &'static [u32],
        flags: AnimatedIconFlags,
    ) -> Option<Self> {
        if !flags.is_valid() || !validate_lottie_words(words) {
            return None;
        }
        let hash = compute_lottie_resource_hash(words);
        // SAFETY: `validate_lottie_words(words)` succeeded (enforcing `MAX_LOTTIE_WORDS <=
        // MAX_RESOURCE_WORDS`), `hash` matches `LottieAsset::KIND.0`, and `LottieAsset` embeds
        // zero child resources.
        let baked = unsafe { BakedLottieWords::new_unchecked(words, hash) };
        Some(Self { name, baked, flags })
    }

    /// Full canonical `"<prefix>:<name>"` identifier.
    #[inline]
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// Canonical `Key64` (`const fn xxh64`) of [`Self::name`].
    #[inline]
    #[must_use]
    pub const fn key(self) -> Key64 {
        Key64::of(self.name)
    }

    /// Raw pre-validated `'static` `NVLT` v2 words backing this icon.
    #[inline]
    #[must_use]
    pub const fn words(self) -> &'static [u32] {
        self.baked.as_slice()
    }

    /// Zero-allocation, `const`-evaluable [`LottieAsset`] borrowing `'static` words directly.
    #[inline]
    #[must_use]
    pub const fn to_asset(self) -> LottieAsset {
        LottieAsset::from_baked_words(self.baked)
    }

    /// Zero-copy borrowed [`LottieAssetView<'static>`] over this icon's `NVLT` v2 words.
    #[inline]
    #[must_use]
    pub const fn view(self) -> LottieAssetView<'static> {
        LottieAssetView::from_baked(self.baked)
    }

    /// Per-icon metadata flags (`MIRROR_RTL`, `MULTICOLOR`, `HAS_SLOTS`, `STATEFUL`).
    #[inline]
    #[must_use]
    pub const fn flags(self) -> AnimatedIconFlags {
        self.flags
    }

    /// Whether this icon defaults to horizontal mirroring under RTL layouts.
    #[inline]
    #[must_use]
    pub const fn mirror_rtl(self) -> bool {
        self.flags.mirror_rtl()
    }

    /// Whether this icon carries fixed multicolor paints.
    #[inline]
    #[must_use]
    pub const fn multicolor(self) -> bool {
        self.flags.multicolor()
    }

    /// Whether this icon exposes Lottie 2.0 property `slots`.
    #[inline]
    #[must_use]
    pub const fn has_slots(self) -> bool {
        self.flags.has_slots()
    }

    /// Whether this icon exposes stateful toggle markers or reverse choreography.
    #[inline]
    #[must_use]
    pub const fn stateful(self) -> bool {
        self.flags.stateful()
    }

    /// Converts into a [`ResolvedAnimatedIcon`] with **zero heap allocations**.
    #[inline]
    #[must_use]
    pub const fn resolve(self) -> ResolvedAnimatedIcon {
        ResolvedAnimatedIcon {
            asset: self.to_asset(),
            flags: self.flags,
        }
    }
}

impl PartialEq for AnimatedIconDef {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.flags == other.flags
            && (core::ptr::eq(self.words(), other.words()) || self.words() == other.words())
    }
}

impl Eq for AnimatedIconDef {}

/// A resolved animated icon ready to bind onto an `nv.lottie` node (`LottieSpec`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAnimatedIcon {
    /// Compiled flat `nv.res.lottie` (`NVLT` v2) animation payload.
    pub asset: LottieAsset,
    /// Per-icon metadata flags (RTL mirroring, multicolor, slots, stateful).
    pub flags: AnimatedIconFlags,
}

impl ResolvedAnimatedIcon {
    /// Creates a resolved animated icon from `asset` and `flags`.
    #[inline]
    #[must_use]
    pub const fn new(asset: LottieAsset, flags: AnimatedIconFlags) -> Self {
        Self { asset, flags }
    }

    /// Returns `true` if this icon should be mirrored horizontally under RTL layouts.
    #[inline]
    #[must_use]
    pub const fn mirror_rtl(&self) -> bool {
        self.flags.mirror_rtl()
    }

    /// Returns `true` if this icon uses fixed multicolor paints.
    #[inline]
    #[must_use]
    pub const fn multicolor(&self) -> bool {
        self.flags.multicolor()
    }

    /// Returns `true` if this icon exposes Lottie 2.0 property slots.
    #[inline]
    #[must_use]
    pub const fn has_slots(&self) -> bool {
        self.flags.has_slots()
    }

    /// Returns `true` if this icon exposes stateful markers or reverse choreography.
    #[inline]
    #[must_use]
    pub const fn stateful(&self) -> bool {
        self.flags.stateful()
    }
}

impl From<AnimatedIconDef> for ResolvedAnimatedIcon {
    #[inline]
    fn from(def: AnimatedIconDef) -> Self {
        def.resolve()
    }
}
