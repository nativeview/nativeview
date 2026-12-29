//! Flat `FlatResource` (`nv.res.box_borders`) carrying optional per-side border overrides
//! (`width`, `color`, `style` per `[Top, Right, Bottom, Left]` with optional RTL logical-inline
//! swapping) and a layout-neutral decoupled focus/accent ring (`ring_width`, `ring_color`,
//! `ring_offset_width`, `ring_offset_color`, `ring_inset`), plus optional trailing
//! `SemanticColorSlot`s for zero-reconcile live theme flips.

mod dash;
mod masks;
mod view;
pub use dash::{DashAlign, DashPattern, StrokeCap};
pub use masks::{BorderSideMask, RingFlags};
pub use view::{BoxBordersView, ResolvedBoxBorders, ResolvedRing, ResolvedSideBorder};

use nativeview_abi::num::canonical_f32_bits;
use nativeview_abi::{
    ColorRgba, NV_BOX_BORDERS_DASH_WORDS, NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS,
    NV_BOX_BORDERS_FLAG_LOGICAL_INLINE, NV_BOX_BORDERS_FLAG_RING_COLOR,
    NV_BOX_BORDERS_FLAG_RING_INSET, NV_BOX_BORDERS_FLAG_RING_INSET_SET,
    NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR, NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH,
    NV_BOX_BORDERS_FLAG_RING_WIDTH, NV_BOX_BORDERS_MAX_WORDS, NV_BOX_BORDERS_RING_ANY_MASK,
    NV_BOX_BORDERS_RING_WORDS, NV_BOX_BORDERS_SEMANTIC_WORDS, NV_BOX_BORDERS_SIDES_WORDS,
    NV_BOX_BORDERS_SIDE_COLOR_SHIFT, NV_BOX_BORDERS_SIDE_STYLE_SHIFT,
    NV_BOX_BORDERS_SIDE_WIDTH_SHIFT, NV_BOX_BORDERS_STYLE_BITS_PER_SIDE,
    NV_BOX_BORDERS_STYLE_BITS_SHIFT, NV_BOX_BORDERS_STYLE_MASK, SEMANTIC_COLOR_COUNT,
};
use nativeview_store::{FlatResource, Rgba, SemanticColorSlot};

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
    };

    /// Returns `true` when neither any per-side override, focus ring, nor dash pattern is set.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        !self.has_sides() && !self.has_ring() && !self.has_dash()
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

    /// Converts logical inline slots (`Left`=start, `Right`=end) into physical slots for `is_rtl`.
    #[inline]
    pub fn resolve_logical_inline(&mut self, is_rtl: bool) {
        if !self.logical_inline {
            return;
        }
        if is_rtl {
            let swap_bit = |mask: BorderSideMask| -> BorderSideMask {
                let m = mask.0;
                let b1 = (m >> 1) & 1;
                let b3 = (m >> 3) & 1;
                BorderSideMask((m & !0b1010) | (b3 << 1) | (b1 << 3))
            };
            self.side_width_mask = swap_bit(self.side_width_mask);
            self.side_color_mask = swap_bit(self.side_color_mask);
            self.side_style_mask = swap_bit(self.side_style_mask);
            self.widths.swap(1, 3);
            self.colors.swap(1, 3);
            self.styles.swap(1, 3);
            self.semantic_slots.swap(1, 3);
        }
        self.logical_inline = false;
    }

    /// Merges `patch` on top of `self` in cascade order, resolving logical inline edges via `is_rtl`
    /// whenever physical and logical side overrides meet. Zero heap allocations.
    pub fn merge_from(&mut self, patch: &Self, is_rtl: bool) {
        if patch.has_sides() {
            let mut p = *patch;
            if self.has_sides() && self.logical_inline != p.logical_inline {
                self.resolve_logical_inline(is_rtl);
                p.resolve_logical_inline(is_rtl);
            } else if !self.has_sides() {
                self.logical_inline = p.logical_inline;
            }
            for i in 0..4 {
                let bit = BorderSideMask(1u8 << i);
                if p.side_width_mask.has_side(i) {
                    self.side_width_mask |= bit;
                    self.widths[i] = p.widths[i];
                }
                if p.side_color_mask.has_side(i) {
                    self.side_color_mask |= bit;
                    self.colors[i] = p.colors[i];
                    self.semantic_slots[i] = p.semantic_slots[i];
                }
                if p.side_style_mask.has_side(i) {
                    self.side_style_mask |= bit;
                    self.styles[i] = p.styles[i];
                }
            }
        }
        let rf = patch.ring_flags.0;
        if (rf & NV_BOX_BORDERS_FLAG_RING_WIDTH) != 0 {
            self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_WIDTH;
            self.ring_width = patch.ring_width;
        }
        if (rf & NV_BOX_BORDERS_FLAG_RING_COLOR) != 0 {
            self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_COLOR;
            self.ring_color = patch.ring_color;
            self.semantic_slots[SEM_SLOT_RING] = patch.semantic_slots[SEM_SLOT_RING];
        }
        if (rf & NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) != 0 {
            self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH;
            self.ring_offset_width = patch.ring_offset_width;
        }
        if (rf & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0 {
            self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR;
            self.ring_offset_color = patch.ring_offset_color;
            self.semantic_slots[SEM_SLOT_RING_OFFSET] = patch.semantic_slots[SEM_SLOT_RING_OFFSET];
        }
        if (rf & NV_BOX_BORDERS_FLAG_RING_INSET_SET) != 0 {
            self.ring_flags.0 |= NV_BOX_BORDERS_FLAG_RING_INSET_SET;
            self.ring_inset = patch.ring_inset;
        }
        if let Some(dash) = patch.dash.filter(|d| d.is_wire_valid()) {
            self.dash = Some(dash);
        }
    }

    /// Resolves all bound semantic color slots against `palette` into concrete `Rgba` fields,
    /// returning `true` if any color changed. Clears `semantic_slots` when `strip_slots` is `true`
    /// (for native host publication).
    pub fn resolve_palette(
        &mut self,
        palette: &[ColorRgba; SEMANTIC_COLOR_COUNT],
        strip_slots: bool,
    ) -> bool {
        let mut changed = false;
        for i in 0..4 {
            if self.side_color_mask.has_side(i)
                && let Some(c) = self.semantic_slots[i].resolve(palette)
            {
                let rgba = Rgba::from(c);
                if self.colors[i] != rgba {
                    self.colors[i] = rgba;
                    changed = true;
                }
            }
        }
        if self.ring_flags.intersects_bits(NV_BOX_BORDERS_FLAG_RING_COLOR)
            && let Some(c) = self.semantic_slots[SEM_SLOT_RING].resolve(palette)
        {
            let rgba = Rgba::from(c);
            if self.ring_color != rgba {
                self.ring_color = rgba;
                changed = true;
            }
        }
        if self.ring_flags.intersects_bits(NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR)
            && let Some(c) = self.semantic_slots[SEM_SLOT_RING_OFFSET].resolve(palette)
        {
            let rgba = Rgba::from(c);
            if self.ring_offset_color != rgba {
                self.ring_offset_color = rgba;
                changed = true;
            }
        }
        if strip_slots && self.has_semantic_slots() {
            self.semantic_slots = [SemanticColorSlot::NONE; 6];
            changed = true;
        }
        changed
    }

    /// Encodes `self` into a fixed stack buffer `[u32; BOX_BORDERS_MAX_WORDS]`, returning the
    /// number of valid words written (`0` when `self.is_empty()` or invalid). Zero heap allocations.
    pub fn to_words_buf(&self) -> ([u32; BOX_BORDERS_MAX_WORDS], usize) {
        let mut buf = [0u32; BOX_BORDERS_MAX_WORDS];
        if self.is_empty() {
            return (buf, 0);
        }
        let sw = self.side_width_mask.0 & 0x0F;
        let sc = self.side_color_mask.0 & 0x0F;
        let ss = self.side_style_mask.0 & 0x0F;
        let has_sides = (sw | sc | ss) != 0;
        let rf = self.ring_flags.0 & NV_BOX_BORDERS_RING_ANY_MASK;
        let has_ring = rf != 0;

        let mut flags = u32::from(sw) << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT
            | u32::from(sc) << NV_BOX_BORDERS_SIDE_COLOR_SHIFT
            | u32::from(ss) << NV_BOX_BORDERS_SIDE_STYLE_SHIFT
            | rf;
        if (rf & NV_BOX_BORDERS_FLAG_RING_INSET_SET) != 0 && self.ring_inset {
            flags |= NV_BOX_BORDERS_FLAG_RING_INSET;
        }
        if has_sides && self.logical_inline {
            flags |= NV_BOX_BORDERS_FLAG_LOGICAL_INLINE;
        }
        for (i, &style) in self.styles.iter().enumerate() {
            if (ss & (1u8 << i)) != 0 {
                let s = style as u32;
                flags |= (s & NV_BOX_BORDERS_STYLE_MASK)
                    << (NV_BOX_BORDERS_STYLE_BITS_SHIFT
                        + (i as u32) * NV_BOX_BORDERS_STYLE_BITS_PER_SIDE);
            }
        }

        // Canonicalize semantic slots: only keep slots whose channel presence bit is set.
        let mut sem = [SemanticColorSlot::NONE; 6];
        let mut any_sem = false;
        for i in 0..4 {
            if (sc & (1u8 << i)) != 0 && self.semantic_slots[i].is_some() {
                sem[i] = self.semantic_slots[i];
                any_sem = true;
            }
        }
        if (rf & NV_BOX_BORDERS_FLAG_RING_COLOR) != 0 && self.semantic_slots[SEM_SLOT_RING].is_some()
        {
            sem[SEM_SLOT_RING] = self.semantic_slots[SEM_SLOT_RING];
            any_sem = true;
        }
        if (rf & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0
            && self.semantic_slots[SEM_SLOT_RING_OFFSET].is_some()
        {
            sem[SEM_SLOT_RING_OFFSET] = self.semantic_slots[SEM_SLOT_RING_OFFSET];
            any_sem = true;
        }
        if any_sem {
            flags |= NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS;
        }

        let mut len = 0usize;
        buf[len] = flags;
        len += 1;

        if has_sides {
            for i in 0..4 {
                if (sw & (1u8 << i)) != 0 {
                    let w = self.widths[i];
                    if !w.is_finite() || w < 0.0 {
                        return ([0; BOX_BORDERS_MAX_WORDS], 0);
                    }
                    buf[len + i] = canonical_f32_bits(w);
                }
                if (sc & (1u8 << i)) != 0 {
                    buf[len + 4 + i] = self.colors[i].0;
                }
            }
            len += NV_BOX_BORDERS_SIDES_WORDS as usize;
        }

        if has_ring {
            if (rf & NV_BOX_BORDERS_FLAG_RING_WIDTH) != 0 {
                if !self.ring_width.is_finite() || self.ring_width < 0.0 {
                    return ([0; BOX_BORDERS_MAX_WORDS], 0);
                }
                buf[len] = canonical_f32_bits(self.ring_width);
            }
            if (rf & NV_BOX_BORDERS_FLAG_RING_COLOR) != 0 {
                buf[len + 1] = self.ring_color.0;
            }
            if (rf & NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) != 0 {
                if !self.ring_offset_width.is_finite() || self.ring_offset_width < 0.0 {
                    return ([0; BOX_BORDERS_MAX_WORDS], 0);
                }
                buf[len + 2] = canonical_f32_bits(self.ring_offset_width);
            }
            if (rf & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0 {
                buf[len + 3] = self.ring_offset_color.0;
            }
            len += NV_BOX_BORDERS_RING_WORDS as usize;
        }

        if any_sem {
            buf[len] = u32::from(sem[0].raw()) | (u32::from(sem[1].raw()) << 16);
            buf[len + 1] = u32::from(sem[2].raw()) | (u32::from(sem[3].raw()) << 16);
            buf[len + 2] = u32::from(sem[4].raw()) | (u32::from(sem[5].raw()) << 16);
            len += NV_BOX_BORDERS_SEMANTIC_WORDS as usize;
        }

        let valid_dash = self.dash.filter(|d| d.is_wire_valid());
        if let Some(d) = valid_dash {
            buf[len] = canonical_f32_bits(d.on);
            buf[len + 1] = canonical_f32_bits(d.off);
            buf[len + 2] = d.meta_word();
            len += NV_BOX_BORDERS_DASH_WORDS as usize;
        }

        debug_assert!(Self::validate(&buf[..len]));
        (buf, len)
    }

    /// Resolves effective layout border widths `[Top, Right, Bottom, Left]` given scalar
    /// `Visual::{border_width, border_style}` and `is_rtl`. Zero allocations.
    #[inline]
    pub fn resolve_layout_widths(
        base_width: f32,
        base_style: BorderStyle,
        borders: Option<&Self>,
        is_rtl: bool,
    ) -> [f32; 4] {
        let base_w = if base_style == BorderStyle::None || !base_width.is_finite() || base_width <= 0.0 {
            0.0
        } else {
            base_width
        };
        let Some(b) = borders else {
            return [base_w; 4];
        };
        if !b.has_sides() {
            return [base_w; 4];
        }
        let mut out = [base_w; 4];
        let raw_base = sanitize_non_neg(base_width);
        for (phys, dst) in out.iter_mut().enumerate() {
            let slot = if b.logical_inline && is_rtl {
                match phys {
                    1 => 3,
                    3 => 1,
                    _ => phys,
                }
            } else {
                phys
            };
            let style = if b.side_style_mask.has_side(slot) {
                b.styles[slot]
            } else {
                base_style
            };
            if style == BorderStyle::None {
                *dst = 0.0;
                continue;
            }
            let w = if b.side_width_mask.has_side(slot) {
                b.widths[slot]
            } else {
                raw_base
            };
            *dst = sanitize_non_neg(w);
        }
        out
    }
}

