//! Flat `FlatResource` (`nv.res.box_borders`) carrying optional per-side border overrides
//! (`width`, `color`, `style` per `[Top, Right, Bottom, Left]` with optional RTL logical-inline
//! swapping) and a layout-neutral decoupled focus/accent ring (`ring_width`, `ring_color`,
//! `ring_offset_width`, `ring_offset_color`, `ring_inset`), plus optional trailing
//! `SemanticColorSlot`s for zero-reconcile live theme flips.

mod codec;
mod dash;
mod masks;
mod stripe;
mod view;
pub use dash::{DashAlign, DashPattern, StrokeCap};
pub use masks::{BorderSideMask, RingFlags};
pub use stripe::{EdgeStripe, EdgeStripeSide, ResolvedEdgeStripe};
pub use view::{BoxBordersView, ResolvedBoxBorders, ResolvedRing, ResolvedSideBorder};

use nativeview_abi::{
    NV_BOX_BORDERS_FLAG_RING_COLOR, NV_BOX_BORDERS_FLAG_RING_INSET_SET,
    NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR, NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH,
    NV_BOX_BORDERS_FLAG_RING_WIDTH, NV_BOX_BORDERS_MAX_WORDS, NV_BOX_BORDERS_RING_ANY_MASK,
};
use nativeview_store::{Rgba, SemanticColorSlot};

use crate::tables::visual::BorderStyle;

/// Maximum `u32` words occupied by one encoded [`BoxBorders`] payload.
pub const BOX_BORDERS_MAX_WORDS: usize = NV_BOX_BORDERS_MAX_WORDS as usize;

/// Semantic color slot index for top side border color.
pub const SEM_SLOT_TOP: usize = 0;
/// Semantic color slot index for right (or inline-end) side border color.
pub const SEM_SLOT_RIGHT: usize = 1;
/// Semantic color slot index for bottom side border color.
pub const SEM_SLOT_BOTTOM: usize = 2;
/// Semantic color slot index for left (or inline-start) side border color.
pub const SEM_SLOT_LEFT: usize = 3;
/// Semantic color slot index for focus ring color.
pub const SEM_SLOT_RING: usize = 4;
/// Semantic color slot index for focus ring offset color.
pub const SEM_SLOT_RING_OFFSET: usize = 5;

#[inline(always)]
pub(super) fn sanitize_non_neg(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Outward paint/damage expansion beyond a node's border box caused by a decoupled focus ring.
/// Returns `0.0` when `inset` is true or `width` is non-positive/non-finite.
#[inline]
pub const fn ring_outset_extent(width: f32, offset: f32, inset: bool) -> f32 {
    if inset || !width.is_finite() || width <= 0.0 {
        return 0.0;
    }
    let off = if offset.is_finite() && offset > 0.0 { offset } else { 0.0 };
    let extent = off + width;
    if extent.is_finite() && extent > 0.0 { extent } else { 0.0 }
}

/// Owned stack-resident (`Copy`) per-side border overrides and decoupled layout-neutral focus ring.
///
/// Unset side attributes inherit `Visual::{border_width, border_color, border_style}`. Explicitly
/// setting a side's width to `0.0` or style to [`BorderStyle::None`] suppresses that side's border.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxBorders {
    /// 4-bit mask (`bit i = 1` => side `i` has an explicit width in [`Self::widths`]).
    pub side_width_mask: BorderSideMask,
    /// 4-bit mask (`bit i = 1` => side `i` has an explicit color in [`Self::colors`]).
    pub side_color_mask: BorderSideMask,
    /// 4-bit mask (`bit i = 1` => side `i` has an explicit style in [`Self::styles`]).
    pub side_style_mask: BorderSideMask,
    /// When `true`, `Left` (index 3) is logical inline-start and `Right` (index 1) is logical
    /// inline-end (swapped when `Layout::direction` resolves to RTL).
    pub logical_inline: bool,
    /// Per-side border widths `[Top, Right, Bottom, Left]` in logical pixels (`>= 0.0`).
    pub widths: [f32; 4],
    /// Per-side border colors `[Top, Right, Bottom, Left]`.
    pub colors: [Rgba; 4],
    /// Per-side border styles `[Top, Right, Bottom, Left]`.
    pub styles: [BorderStyle; 4],
    /// Presence flags for ring channels (`NV_BOX_BORDERS_FLAG_RING_*`, bits 12..17).
    pub ring_flags: RingFlags,
    /// Decoupled focus ring stroke width in logical pixels (`>= 0.0`).
    pub ring_width: f32,
    /// Decoupled focus ring color.
    pub ring_color: Rgba,
    /// Decoupled focus ring offset width in logical pixels (`>= 0.0`).
    pub ring_offset_width: f32,
    /// Decoupled focus ring offset band color (`TRANSPARENT` = transparent gap / theme default).
    pub ring_offset_color: Rgba,
    /// `true` when the focus ring paints inset inside the border box (`ring-inset`).
    pub ring_inset: bool,
    /// Optional semantic color bindings `[top, right, bottom, left, ring, ring_offset]`.
    pub semantic_slots: [SemanticColorSlot; 6],
    /// Optional custom dash pattern carried in the trailing 3 words of `nv.res.box_borders`.
    pub dash: Option<DashPattern>,
    /// Optional layout-neutral accent edge stripe carried in the trailing 2 words of `nv.res.box_borders`.
    pub stripe: Option<EdgeStripe>,
}

impl Default for BoxBorders {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl BoxBorders {
    /// Default Tailwind v4 focus ring color (`rgba(59, 130, 246, 0.5)`) used when `ring` / `ring-2`
    /// is specified without an explicit `ring-<color>`.
    pub const DEFAULT_RING_COLOR: Rgba = Rgba::new(59, 130, 246, 128);

    /// Empty [`BoxBorders`] with no per-side overrides and no focus ring.
    pub const EMPTY: Self = Self {
        side_width_mask: BorderSideMask::EMPTY,
        side_color_mask: BorderSideMask::EMPTY,
        side_style_mask: BorderSideMask::EMPTY,
        logical_inline: false,
        widths: [0.0; 4],
        colors: [Rgba::TRANSPARENT; 4],
        styles: [BorderStyle::Solid; 4],
        ring_flags: RingFlags::EMPTY,
        ring_width: 0.0,
        ring_color: Rgba::TRANSPARENT,
        ring_offset_width: 0.0,
        ring_offset_color: Rgba::TRANSPARENT,
        ring_inset: false,
        semantic_slots: [SemanticColorSlot::NONE; 6],
        dash: None,
        stripe: None,
    };

    /// Returns `true` when neither any per-side override, focus ring, dash pattern, nor accent
    /// edge stripe is set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        !self.has_sides() && !self.has_ring() && !self.has_dash() && !self.has_stripe()
    }

    /// Returns `true` when a wire-valid custom [`DashPattern`] is attached.
    #[inline]
    pub const fn has_dash(&self) -> bool {
        match self.dash {
            Some(d) => d.is_wire_valid(),
            None => false,
        }
    }

    /// Returns `true` when at least one per-side width, color, or style bit is set.
    #[inline]
    pub const fn has_sides(&self) -> bool {
        ((self.side_width_mask.0 | self.side_color_mask.0 | self.side_style_mask.0) & 0x0F) != 0
    }

    /// Returns `true` when at least one ring field presence flag is set.
    #[inline]
    pub const fn has_ring(&self) -> bool {
        (self.ring_flags.0 & NV_BOX_BORDERS_RING_ANY_MASK) != 0
    }

    /// Returns `true` when any of the 6 semantic color slots is bound.
    #[inline]
    pub const fn has_semantic_slots(&self) -> bool {
        self.semantic_slots[0].is_some()
            || self.semantic_slots[1].is_some()
            || self.semantic_slots[2].is_some()
            || self.semantic_slots[3].is_some()
            || self.semantic_slots[4].is_some()
            || self.semantic_slots[5].is_some()
    }

    /// Sets explicit width for side `idx` (`0=Top, 1=Right, 2=Bottom, 3=Left`).
    #[inline]
    pub fn set_side_width(&mut self, idx: usize, width: f32) {
        if idx < 4 {
            self.side_width_mask.set_side(idx);
            self.widths[idx] = sanitize_non_neg(width);
        }
    }

    /// Sets explicit concrete color for side `idx`, clearing any semantic binding on that side.
    #[inline]
    pub fn set_side_color(&mut self, idx: usize, color: Rgba) {
        if idx < 4 {
            self.side_color_mask.set_side(idx);
            self.colors[idx] = color;
            self.semantic_slots[idx] = SemanticColorSlot::NONE;
        }
    }

    /// Sets explicit color and semantic binding for side `idx`.
    #[inline]
    pub fn set_side_color_semantic(&mut self, idx: usize, fallback: Rgba, slot: SemanticColorSlot) {
        if idx < 4 {
            self.side_color_mask.set_side(idx);
            self.colors[idx] = fallback;
            self.semantic_slots[idx] = slot;
        }
    }

    /// Sets explicit style for side `idx`.
    #[inline]
    pub fn set_side_style(&mut self, idx: usize, style: BorderStyle) {
        if idx < 4 {
            self.side_style_mask.set_side(idx);
            self.styles[idx] = style;
        }
    }

    /// Clears all per-side width overrides (used when shorthand `border_width` overrides all sides).
    #[inline]
    pub fn clear_side_widths(&mut self) {
        self.side_width_mask = BorderSideMask::EMPTY;
        self.widths = [0.0; 4];
        if !self.has_sides() {
            self.logical_inline = false;
        }
    }

    /// Clears all per-side color overrides (used when shorthand `border_color` overrides all sides).
    #[inline]
    pub fn clear_side_colors(&mut self) {
        self.side_color_mask = BorderSideMask::EMPTY;
        self.colors = [Rgba::TRANSPARENT; 4];
        self.semantic_slots[..4].fill(SemanticColorSlot::NONE);
        if !self.has_sides() {
            self.logical_inline = false;
        }
    }

    /// Clears all per-side style overrides (used when shorthand `border_style` overrides all sides).
    #[inline]
    pub fn clear_side_styles(&mut self) {
        self.side_style_mask = BorderSideMask::EMPTY;
        self.styles = [BorderStyle::Solid; 4];
        if !self.has_sides() {
            self.logical_inline = false;
        }
    }

    /// Sets decoupled focus ring width in logical pixels (`>= 0.0`).
    #[inline]
    pub fn set_ring_width(&mut self, width: f32) {
        self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_WIDTH;
        self.ring_width = sanitize_non_neg(width);
    }

    /// Sets decoupled focus ring concrete color, clearing any semantic ring binding.
    #[inline]
    pub fn set_ring_color(&mut self, color: Rgba) {
        self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_COLOR;
        self.ring_color = color;
        self.semantic_slots[SEM_SLOT_RING] = SemanticColorSlot::NONE;
    }

    /// Sets decoupled focus ring color and semantic binding.
    #[inline]
    pub fn set_ring_color_semantic(&mut self, fallback: Rgba, slot: SemanticColorSlot) {
        self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_COLOR;
        self.ring_color = fallback;
        self.semantic_slots[SEM_SLOT_RING] = slot;
    }

    /// Sets decoupled focus ring offset width in logical pixels (`>= 0.0`).
    #[inline]
    pub fn set_ring_offset_width(&mut self, width: f32) {
        self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH;
        self.ring_offset_width = sanitize_non_neg(width);
    }

    /// Sets decoupled focus ring offset concrete color, clearing any semantic binding.
    #[inline]
    pub fn set_ring_offset_color(&mut self, color: Rgba) {
        self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR;
        self.ring_offset_color = color;
        self.semantic_slots[SEM_SLOT_RING_OFFSET] = SemanticColorSlot::NONE;
    }

    /// Sets decoupled focus ring offset color and semantic binding.
    #[inline]
    pub fn set_ring_offset_color_semantic(&mut self, fallback: Rgba, slot: SemanticColorSlot) {
        self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR;
        self.ring_offset_color = fallback;
        self.semantic_slots[SEM_SLOT_RING_OFFSET] = slot;
    }

    /// Sets decoupled focus ring inset polarity (`ring-inset`).
    #[inline]
    pub fn set_ring_inset(&mut self, inset: bool) {
        self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_INSET_SET;
        self.ring_inset = inset;
    }

    /// Explicitly clears the focus ring (`ring-0`, transparent, offset 0, outset).
    #[inline]
    pub fn set_ring_none(&mut self) {
        self.set_ring_width(0.0);
        self.set_ring_color(Rgba::TRANSPARENT);
        self.set_ring_offset_width(0.0);
        self.set_ring_offset_color(Rgba::TRANSPARENT);
        self.set_ring_inset(false);
    }

    /// Sets a custom border [`DashPattern`], sanitizing non-negative lengths. Patterns with a
    /// non-positive or non-finite period (`on + off`) clear `self.dash` to `None`.
    #[inline]
    pub fn set_dash(&mut self, pattern: DashPattern) {
        if !pattern.on.is_finite() || !pattern.off.is_finite() {
            self.dash = None;
            return;
        }
        let sanitized = DashPattern {
            on: sanitize_non_neg(pattern.on),
            off: sanitize_non_neg(pattern.off),
            cap: pattern.cap,
            align: pattern.align,
        };
        self.dash = sanitized.is_wire_valid().then_some(sanitized);
    }

    /// Clears any custom border [`DashPattern`].
    #[inline]
    pub fn clear_dash(&mut self) {
        self.dash = None;
    }
}

