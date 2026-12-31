//! Merging, live palette resolution, wire encoding, and layout-width resolution for [`BoxBorders`].

use nativeview_abi::num::canonical_f32_bits;
use nativeview_abi::runtime::NV_BOX_BORDERS_STRIPE_WORDS;
use nativeview_abi::{
    ColorRgba, NV_BOX_BORDERS_DASH_WORDS, NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS,
    NV_BOX_BORDERS_FLAG_LOGICAL_INLINE, NV_BOX_BORDERS_FLAG_RING_COLOR,
    NV_BOX_BORDERS_FLAG_RING_INSET, NV_BOX_BORDERS_FLAG_RING_INSET_SET,
    NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR, NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH,
    NV_BOX_BORDERS_FLAG_RING_WIDTH, NV_BOX_BORDERS_RING_ANY_MASK, NV_BOX_BORDERS_RING_WORDS,
    NV_BOX_BORDERS_SEMANTIC_WORDS, NV_BOX_BORDERS_SIDES_WORDS, NV_BOX_BORDERS_SIDE_COLOR_SHIFT,
    NV_BOX_BORDERS_SIDE_STYLE_SHIFT, NV_BOX_BORDERS_SIDE_WIDTH_SHIFT,
    NV_BOX_BORDERS_STYLE_BITS_PER_SIDE, NV_BOX_BORDERS_STYLE_BITS_SHIFT,
    NV_BOX_BORDERS_STYLE_MASK, SEMANTIC_COLOR_COUNT,
};
use nativeview_store::{FlatResource, Rgba, SemanticColorSlot};

use crate::tables::visual::BorderStyle;

use super::{
    sanitize_non_neg, BorderSideMask, BoxBorders, BOX_BORDERS_MAX_WORDS, SEM_SLOT_RING,
    SEM_SLOT_RING_OFFSET,
};

impl BoxBorders {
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
        if let Some(stripe) = patch.stripe.filter(|s| s.is_wire_valid()) {
            self.stripe = Some(stripe);
        }
    }

    /// Resolves all bound semantic color slots (sides, ring, ring-offset, and stripe) against
    /// `palette` into concrete `Rgba` fields, returning `true` if any color or slot changed.
    /// Clears semantic slot bindings when `strip_slots` is `true` (for native host publication).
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
        if let Some(ref mut stripe) = self.stripe
            && let Some(role) = stripe.semantic_role
            && let Some(&c) = palette.get(usize::from(role))
        {
            let rgba = Rgba::from(c);
            if stripe.color != rgba {
                stripe.color = rgba;
                changed = true;
            }
            if strip_slots {
                stripe.semantic_role = None;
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

        let valid_stripe = self.stripe.filter(|s| s.is_wire_valid());
        if let Some(s) = valid_stripe {
            let [w0, w1] = s.encode_words();
            buf[len] = w0;
            buf[len + 1] = w1;
            len += NV_BOX_BORDERS_STRIPE_WORDS as usize;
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
        let base_w =
            if base_style == BorderStyle::None || !base_width.is_finite() || base_width <= 0.0 {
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
