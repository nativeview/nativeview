//! Bitflag types for the Visual Layout Inspector: [`InspectorFlags`], [`StackingReasonFlags`],
//! and [`LayoutWarningFlags`].

use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, BitXor, Not};

/// Bitflags selecting which live Visual Layout Inspector overlays are active.
///
/// `InspectorFlags::NONE` (`0`) is the default disabled state.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct InspectorFlags(u8);

impl InspectorFlags {
    /// Inspector disabled (no overlays active).
    pub const NONE: Self = Self(0);
    /// Render CSS margin/border/padding/content box-model highlights for the inspected node.
    pub const BOX_MODEL: Self = Self(1 << 0);
    /// Render decaying border flashes around nodes touched by recent commits.
    pub const PAINT_FLASHES: Self = Self(1 << 1);
    /// Render stacking-context badges (`SC`, `z-index`, top-layer) on participating nodes.
    pub const STACKING_BADGES: Self = Self(1 << 2);
    /// Render diagnostic badges for zero-size collapse, overflow clipping, and offscreen nodes.
    pub const LAYOUT_WARNINGS: Self = Self(1 << 3);
    /// Interactive hover/click node-picker mode.
    pub const PICKER_MODE: Self = Self(1 << 4);
    /// Union of all inspector overlay flags.
    pub const ALL: Self = Self(
        Self::BOX_MODEL.0
            | Self::PAINT_FLASHES.0
            | Self::STACKING_BADGES.0
            | Self::LAYOUT_WARNINGS.0
            | Self::PICKER_MODE.0,
    );

    /// The inspector toggle shortcut every host binds (devtools convention): `F12`, or
    /// `Cmd/Ctrl+Shift+I` (by key or physical `KeyI`), without `Alt`.
    #[inline]
    pub fn is_toggle_shortcut(key: &str, code: &str, modifiers: nativeview_abi::EventFlags) -> bool {
        let command = modifiers.meta() || modifiers.ctrl();
        !modifiers.alt()
            && ((key == "F12" && !command)
                || (command
                    && modifiers.shift()
                    && (key.eq_ignore_ascii_case("i") || code == "KeyI")))
    }

    /// Constructs flags from raw bits, masking off any undeclared bits.
    #[inline]
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Returns the raw `u8` bitmask.
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns `true` when no inspector flags are enabled.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when at least one inspector overlay flag is enabled.
    #[inline]
    pub const fn is_enabled(self) -> bool {
        self.0 != 0
    }

    /// Returns `true` when every flag in `other` is set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `true` when at least one flag in `other` is set in `self`.
    #[inline]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Returns `self` with all flags in `other` set.
    #[inline]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns `self` with all flags in `other` cleared.
    #[inline]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Returns `self` with all flags in `other` toggled.
    #[inline]
    pub const fn toggle(self, other: Self) -> Self {
        Self(self.0 ^ other.0)
    }
}

impl BitOr for InspectorFlags {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for InspectorFlags {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for InspectorFlags {
    type Output = Self;
    #[inline]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for InspectorFlags {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl BitXor for InspectorFlags {
    type Output = Self;
    #[inline]
    fn bitxor(self, rhs: Self) -> Self {
        Self(self.0 ^ rhs.0)
    }
}

impl Not for InspectorFlags {
    type Output = Self;
    #[inline]
    fn not(self) -> Self {
        Self((!self.0) & Self::ALL.0)
    }
}

/// Reasons a node establishes a real CSS stacking context.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct StackingReasonFlags(u8);

impl StackingReasonFlags {
    /// Node does not establish a real stacking context for any listed reason.
    pub const NONE: Self = Self(0);
    /// Document root (`NodeId::ROOT`).
    pub const ROOT: Self = Self(1 << 0);
    /// Explicit `z-index` on a positioned element or flex/grid item.
    pub const Z_INDEX: Self = Self(1 << 1);
    /// Translucent `Visual::opacity < 1.0`.
    pub const OPACITY: Self = Self(1 << 2);
    /// Non-identity CSS `Transform2D`.
    pub const TRANSFORM: Self = Self(1 << 3);
    /// Explicit `isolation: isolate`.
    pub const ISOLATION: Self = Self(1 << 4);
    /// Open top-layer overlay root.
    pub const TOP_LAYER: Self = Self(1 << 5);
    /// `position: fixed`.
    pub const FIXED: Self = Self(1 << 6);
    /// `position: sticky`.
    pub const STICKY: Self = Self(1 << 7);

    /// Returns the raw `u8` bitmask.
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns `true` when no reason flags are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when every flag in `other` is set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `self` with all flags in `other` set.
    #[inline]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Diagnostic layout anomaly flags computed for an inspected node.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LayoutWarningFlags(u8);

impl LayoutWarningFlags {
    /// No layout warnings detected.
    pub const NONE: Self = Self(0);
    /// Node has children or non-empty text yet resolved to zero width or zero height.
    pub const ZERO_SIZE_COLLAPSE: Self = Self(1 << 0);
    /// Non-scrollable node clips overflow (`overflow: hidden`) while content exceeds its padding box.
    pub const OVERFLOW_CLIP: Self = Self(1 << 1);
    /// Node's visual box lies completely outside the active viewport.
    pub const OFFSCREEN: Self = Self(1 << 2);

    /// Returns the raw `u8` bitmask.
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns `true` when no warning flags are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when every flag in `other` is set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `self` with all flags in `other` set.
    #[inline]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}
