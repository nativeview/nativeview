//! Resolution, zero-copy [`BoxBordersView`], and strict [`FlatResource`] validation for [`BoxBorders`].

use nativeview_abi::{
    ColorRgba, Key64, NV_BOX_BORDERS_ANY_SIDE_MASK, NV_BOX_BORDERS_BORDER_STYLE_MAX,
    NV_BOX_BORDERS_DASH_WORDS, NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS,
    NV_BOX_BORDERS_FLAG_LOGICAL_INLINE, NV_BOX_BORDERS_FLAG_RING_COLOR,
    NV_BOX_BORDERS_FLAG_RING_INSET, NV_BOX_BORDERS_FLAG_RING_INSET_SET,
    NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR, NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH,
    NV_BOX_BORDERS_FLAG_RING_WIDTH, NV_BOX_BORDERS_HEADER_WORDS, NV_BOX_BORDERS_RING_ANY_MASK,
    NV_BOX_BORDERS_RING_WORDS, NV_BOX_BORDERS_SEMANTIC_WORDS, NV_BOX_BORDERS_SIDES_WORDS,
    NV_BOX_BORDERS_SIDE_COLOR_SHIFT, NV_BOX_BORDERS_SIDE_STYLE_SHIFT,
    NV_BOX_BORDERS_SIDE_WIDTH_SHIFT, NV_BOX_BORDERS_STYLE_BITS_PER_SIDE,
    NV_BOX_BORDERS_STYLE_BITS_SHIFT, NV_BOX_BORDERS_STYLE_MASK, SEMANTIC_COLOR_COUNT,
};
use nativeview_store::{FlatResource, Rgba, SemanticColorSlot, ValidatedWords};

use crate::tables::visual::BorderStyle;

use super::{
    sanitize_non_neg, BoxBorders, DashPattern, SEM_SLOT_RING, SEM_SLOT_RING_OFFSET,
};

impl BoxBorders {
    /// Resolves complete per-side borders and optional focus ring against scalar `Visual` defaults,
    /// `is_rtl`, and an optional active semantic color `palette`. Zero allocations.
    #[inline]
    pub fn resolve(
        base_width: f32,
        base_color: Rgba,
        base_style: BorderStyle,
        borders: Option<&Self>,
        is_rtl: bool,
        palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    ) -> ResolvedBoxBorders {
        let raw_base = sanitize_non_neg(base_width);
        let eff_base = if base_style == BorderStyle::None { 0.0 } else { raw_base };
        let default_side = ResolvedSideBorder {
            width: eff_base,
            color: base_color,
            style: base_style,
        };
        let mut sides = [default_side; 4];
        let Some(b) = borders else {
            return ResolvedBoxBorders { sides, ring: None, dash: None };
        };
        if b.has_sides() {
            for phys in 0..4 {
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
                let width = if style == BorderStyle::None {
                    0.0
                } else if b.side_width_mask.has_side(slot) {
                    sanitize_non_neg(b.widths[slot])
                } else {
                    raw_base
                };
                let color = if b.side_color_mask.has_side(slot) {
                    palette
                        .and_then(|p| b.semantic_slots[slot].resolve(p))
                        .map_or(b.colors[slot], Rgba::from)
                } else {
                    base_color
                };
                sides[phys] = ResolvedSideBorder { width, color, style };
            }
        }
        let ring = if b.ring_flags.intersects_bits(NV_BOX_BORDERS_FLAG_RING_WIDTH)
            && b.ring_width.is_finite()
            && b.ring_width > 0.0
        {
            let ring_color = if b.ring_flags.intersects_bits(NV_BOX_BORDERS_FLAG_RING_COLOR) {
                palette
                    .and_then(|p| b.semantic_slots[SEM_SLOT_RING].resolve(p))
                    .map_or(b.ring_color, Rgba::from)
            } else {
                // Default focus ring color when `ring` / `ring-2` is specified without `ring-<color>`:
                Self::DEFAULT_RING_COLOR
            };
            let offset_width = if b.ring_flags.intersects_bits(NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) {
                sanitize_non_neg(b.ring_offset_width)
            } else {
                0.0
            };
            let offset_color = if b.ring_flags.intersects_bits(NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) {
                palette
                    .and_then(|p| b.semantic_slots[SEM_SLOT_RING_OFFSET].resolve(p))
                    .map_or(b.ring_offset_color, Rgba::from)
            } else {
                Rgba::TRANSPARENT
            };
            Some(ResolvedRing {
                width: b.ring_width,
                color: ring_color,
                offset_width,
                offset_color,
                inset: b.ring_flags.intersects_bits(NV_BOX_BORDERS_FLAG_RING_INSET_SET) && b.ring_inset,
            })
        } else {
            None
        };
        ResolvedBoxBorders { sides, ring, dash: b.dash.filter(|d| d.is_wire_valid()) }
    }
}

/// Resolved border properties of a single box edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedSideBorder {
    /// Effective border thickness in logical pixels (`0.0` when suppressed or `BorderStyle::None`).
    pub width: f32,
    /// Effective border RGBA color.
    pub color: Rgba,
    /// Effective border stroke style.
    pub style: BorderStyle,
}

/// Resolved layout-neutral focus/accent ring parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedRing {
    /// Ring stroke thickness in logical pixels (`> 0.0`).
    pub width: f32,
    /// Ring stroke RGBA color.
    pub color: Rgba,
    /// Gap/offset thickness between the border box edge and ring inner edge (`>= 0.0`).
    pub offset_width: f32,
    /// Fill color for the offset band (`TRANSPARENT` = transparent gap).
    pub offset_color: Rgba,
    /// `true` for `ring-inset` (paints inside the border box).
    pub inset: bool,
}

/// Fully resolved per-side borders (`[Top, Right, Bottom, Left]`), optional focus ring, and
/// optional custom dash pattern.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedBoxBorders {
    /// Physical per-side borders `[Top, Right, Bottom, Left]`.
    pub sides: [ResolvedSideBorder; 4],
    /// Optional active focus/accent ring (`width > 0.0`).
    pub ring: Option<ResolvedRing>,
    /// Optional custom dash pattern for dashed/dotted strokes.
    pub dash: Option<DashPattern>,
}

impl ResolvedBoxBorders {
    /// Returns `true` when all 4 sides have identical width, color, and style.
    #[inline]
    pub fn is_uniform_border(&self) -> bool {
        let s0 = self.sides[0];
        self.sides[1] == s0 && self.sides[2] == s0 && self.sides[3] == s0
    }

    /// Returns `true` when at least one side has positive width, non-`None` style, and visible alpha.
    #[inline]
    pub fn has_visible_border(&self) -> bool {
        self.sides
            .iter()
            .any(|s| s.width > 0.0 && s.style != BorderStyle::None && s.color.a() > 0)
    }

    /// Returns `[top, right, bottom, left]` widths in logical pixels.
    #[inline]
    pub const fn widths(&self) -> [f32; 4] {
        [
            self.sides[0].width,
            self.sides[1].width,
            self.sides[2].width,
            self.sides[3].width,
        ]
    }

    /// Returns the effective uniform border width in logical pixels, treating `BorderStyle::None`
    /// as `0.0`. For non-uniform sides, returns the minimum side width so inset geometry (such as
    /// inset shadows) never clips into thinner edges.
    #[inline]
    pub fn uniform_width(&self) -> f32 {
        let eff = |s: ResolvedSideBorder| {
            if s.style == BorderStyle::None { 0.0 } else { sanitize_non_neg(s.width) }
        };
        eff(self.sides[0])
            .min(eff(self.sides[1]))
            .min(eff(self.sides[2]))
            .min(eff(self.sides[3]))
    }
}

/// Zero-copy borrowed view over flat validated `nv.res.box_borders` words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoxBordersView<'a>(&'a [u32]);

impl<'a> BoxBordersView<'a> {
    /// Raw header flags word (`words[0]`).
    #[inline(always)]
    pub const fn flags(self) -> u32 {
        self.0[0]
    }

    /// Returns `true` when per-side border fields are present.
    #[inline(always)]
    pub const fn has_sides(self) -> bool {
        (self.flags() & NV_BOX_BORDERS_ANY_SIDE_MASK) != 0
    }

    /// Returns `true` when focus ring fields are present.
    #[inline(always)]
    pub const fn has_ring(self) -> bool {
        (self.flags() & NV_BOX_BORDERS_RING_ANY_MASK) != 0
    }

    /// Returns `true` when trailing semantic color slots are present.
    #[inline(always)]
    pub const fn has_semantic_slots(self) -> bool {
        (self.flags() & NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS) != 0
    }

    /// Returns `true` when Left/Right encode logical inline-start/inline-end.
    #[inline(always)]
    pub const fn logical_inline(self) -> bool {
        (self.flags() & NV_BOX_BORDERS_FLAG_LOGICAL_INLINE) != 0
    }

    #[inline(always)]
    const fn base_words(self) -> usize {
        NV_BOX_BORDERS_HEADER_WORDS as usize
            + if self.has_sides() { NV_BOX_BORDERS_SIDES_WORDS as usize } else { 0 }
            + if self.has_ring() { NV_BOX_BORDERS_RING_WORDS as usize } else { 0 }
            + if self.has_semantic_slots() { NV_BOX_BORDERS_SEMANTIC_WORDS as usize } else { 0 }
    }

    /// Returns `true` when a trailing 3-word [`DashPattern`] section is present.
    #[inline(always)]
    pub const fn has_dash(self) -> bool {
        self.0.len() == self.base_words() + NV_BOX_BORDERS_DASH_WORDS as usize
    }

    /// Decodes the optional trailing [`DashPattern`], if present.
    #[inline]
    pub fn dash(self) -> Option<DashPattern> {
        let base = self.base_words();
        if self.0.len() != base + NV_BOX_BORDERS_DASH_WORDS as usize {
            return None;
        }
        Some(DashPattern::from_valid_words(&[
            self.0[base],
            self.0[base + 1],
            self.0[base + 2],
        ]))
    }

    /// Decodes this zero-copy view into a stack-resident [`BoxBorders`] value (0 allocations).
    #[inline]
    pub fn to_owned(self) -> BoxBorders {
        let w = self.0;
        let flags = w[0];
        let mut out = BoxBorders::EMPTY;
        out.side_width_mask = super::BorderSideMask(((flags >> NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) & 0x0F) as u8);
        out.side_color_mask = super::BorderSideMask(((flags >> NV_BOX_BORDERS_SIDE_COLOR_SHIFT) & 0x0F) as u8);
        out.side_style_mask = super::BorderSideMask(((flags >> NV_BOX_BORDERS_SIDE_STYLE_SHIFT) & 0x0F) as u8);
        out.logical_inline = (flags & NV_BOX_BORDERS_FLAG_LOGICAL_INLINE) != 0;
        out.ring_flags = super::RingFlags(flags & NV_BOX_BORDERS_RING_ANY_MASK);
        out.ring_inset = (flags & NV_BOX_BORDERS_FLAG_RING_INSET) != 0;

        let mut cursor = NV_BOX_BORDERS_HEADER_WORDS as usize;
        if (flags & NV_BOX_BORDERS_ANY_SIDE_MASK) != 0 {
            for i in 0..4 {
                out.widths[i] = f32::from_bits(w[cursor + i]);
                out.colors[i] = Rgba(w[cursor + 4 + i]);
                let raw_style = (flags
                    >> (NV_BOX_BORDERS_STYLE_BITS_SHIFT
                        + (i as u32) * NV_BOX_BORDERS_STYLE_BITS_PER_SIDE))
                    & NV_BOX_BORDERS_STYLE_MASK;
                out.styles[i] = BorderStyle::from_word(raw_style);
            }
            cursor += NV_BOX_BORDERS_SIDES_WORDS as usize;
        }
        if (flags & NV_BOX_BORDERS_RING_ANY_MASK) != 0 {
            out.ring_width = f32::from_bits(w[cursor]);
            out.ring_color = Rgba(w[cursor + 1]);
            out.ring_offset_width = f32::from_bits(w[cursor + 2]);
            out.ring_offset_color = Rgba(w[cursor + 3]);
            cursor += NV_BOX_BORDERS_RING_WORDS as usize;
        }
        if (flags & NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS) != 0 {
            let s0 = w[cursor];
            let s1 = w[cursor + 1];
            let s2 = w[cursor + 2];
            out.semantic_slots[0] =
                SemanticColorSlot::from_raw((s0 & 0xFFFF) as u16).unwrap_or(SemanticColorSlot::NONE);
            out.semantic_slots[1] =
                SemanticColorSlot::from_raw((s0 >> 16) as u16).unwrap_or(SemanticColorSlot::NONE);
            out.semantic_slots[2] =
                SemanticColorSlot::from_raw((s1 & 0xFFFF) as u16).unwrap_or(SemanticColorSlot::NONE);
            out.semantic_slots[3] =
                SemanticColorSlot::from_raw((s1 >> 16) as u16).unwrap_or(SemanticColorSlot::NONE);
            out.semantic_slots[4] =
                SemanticColorSlot::from_raw((s2 & 0xFFFF) as u16).unwrap_or(SemanticColorSlot::NONE);
            out.semantic_slots[5] =
                SemanticColorSlot::from_raw((s2 >> 16) as u16).unwrap_or(SemanticColorSlot::NONE);
            cursor += NV_BOX_BORDERS_SEMANTIC_WORDS as usize;
        }
        if w.len() == cursor + NV_BOX_BORDERS_DASH_WORDS as usize {
            out.dash = Some(DashPattern::from_valid_words(&[
                w[cursor],
                w[cursor + 1],
                w[cursor + 2],
            ]));
        }
        out
    }
}

impl FlatResource for BoxBorders {
    const KIND: Key64 = Key64::of("nv.res.box_borders");
    type View<'a> = BoxBordersView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let (buf, len) = self.to_words_buf();
        if len == 0 {
            return false;
        }
        out.extend_from_slice(&buf[..len]);
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&flags) = words.first() else {
            return false;
        };
        let has_sides = (flags & NV_BOX_BORDERS_ANY_SIDE_MASK) != 0;
        let has_ring = (flags & NV_BOX_BORDERS_RING_ANY_MASK) != 0;
        let has_sem = (flags & NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS) != 0;
        if (flags & NV_BOX_BORDERS_FLAG_RING_INSET) != 0
            && (flags & NV_BOX_BORDERS_FLAG_RING_INSET_SET) == 0
        {
            return false;
        }
        if (flags & NV_BOX_BORDERS_FLAG_LOGICAL_INLINE) != 0 && !has_sides {
            return false;
        }
        let ss = (flags >> NV_BOX_BORDERS_SIDE_STYLE_SHIFT) & 0x0F;
        for i in 0..4u32 {
            let style = (flags
                >> (NV_BOX_BORDERS_STYLE_BITS_SHIFT + i * NV_BOX_BORDERS_STYLE_BITS_PER_SIDE))
                & NV_BOX_BORDERS_STYLE_MASK;
            if (ss & (1 << i)) != 0 {
                if style > NV_BOX_BORDERS_BORDER_STYLE_MAX {
                    return false;
                }
            } else if style != 0 {
                return false;
            }
        }
        let base_len = NV_BOX_BORDERS_HEADER_WORDS as usize
            + if has_sides { NV_BOX_BORDERS_SIDES_WORDS as usize } else { 0 }
            + if has_ring { NV_BOX_BORDERS_RING_WORDS as usize } else { 0 }
            + if has_sem { NV_BOX_BORDERS_SEMANTIC_WORDS as usize } else { 0 };
        let has_dash = words.len() == base_len + NV_BOX_BORDERS_DASH_WORDS as usize;
        if words.len() != base_len && !has_dash {
            return false;
        }
        if !has_sides && !has_ring && !has_dash {
            return false;
        }

        let mut cursor = NV_BOX_BORDERS_HEADER_WORDS as usize;
        let sw = (flags >> NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) & 0x0F;
        let sc = (flags >> NV_BOX_BORDERS_SIDE_COLOR_SHIFT) & 0x0F;
        let neg_zero = (-0.0f32).to_bits();
        if has_sides {
            for i in 0..4usize {
                let raw_w = words[cursor + i];
                if (sw & (1 << i)) != 0 {
                    if raw_w == neg_zero {
                        return false;
                    }
                    let v = f32::from_bits(raw_w);
                    if !v.is_finite() || v < 0.0 {
                        return false;
                    }
                } else if raw_w != 0 {
                    return false;
                }
                if (sc & (1 << i)) == 0 && words[cursor + 4 + i] != 0 {
                    return false;
                }
            }
            cursor += NV_BOX_BORDERS_SIDES_WORDS as usize;
        }
        if has_ring {
            let raw_rw = words[cursor];
            if (flags & NV_BOX_BORDERS_FLAG_RING_WIDTH) != 0 {
                if raw_rw == neg_zero {
                    return false;
                }
                let v = f32::from_bits(raw_rw);
                if !v.is_finite() || v < 0.0 {
                    return false;
                }
            } else if raw_rw != 0 {
                return false;
            }
            if (flags & NV_BOX_BORDERS_FLAG_RING_COLOR) == 0 && words[cursor + 1] != 0 {
                return false;
            }
            let raw_ow = words[cursor + 2];
            if (flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) != 0 {
                if raw_ow == neg_zero {
                    return false;
                }
                let v = f32::from_bits(raw_ow);
                if !v.is_finite() || v < 0.0 {
                    return false;
                }
            } else if raw_ow != 0 {
                return false;
            }
            if (flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) == 0 && words[cursor + 3] != 0 {
                return false;
            }
            cursor += NV_BOX_BORDERS_RING_WORDS as usize;
        }
        if has_sem {
            let raw_slots = [
                (words[cursor] & 0xFFFF) as u16,
                (words[cursor] >> 16) as u16,
                (words[cursor + 1] & 0xFFFF) as u16,
                (words[cursor + 1] >> 16) as u16,
                (words[cursor + 2] & 0xFFFF) as u16,
                (words[cursor + 2] >> 16) as u16,
            ];
            let channel_present = [
                (sc & (1 << 0)) != 0,
                (sc & (1 << 1)) != 0,
                (sc & (1 << 2)) != 0,
                (sc & (1 << 3)) != 0,
                (flags & NV_BOX_BORDERS_FLAG_RING_COLOR) != 0,
                (flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0,
            ];
            let mut any_bound = false;
            for i in 0..6 {
                let Some(slot) = SemanticColorSlot::from_raw(raw_slots[i]) else {
                    return false;
                };
                if slot.is_some() {
                    if !channel_present[i] {
                        return false;
                    }
                    any_bound = true;
                }
            }
            if !any_bound {
                return false;
            }
            cursor += NV_BOX_BORDERS_SEMANTIC_WORDS as usize;
        }
        if has_dash
            && !DashPattern::validate_words(&[
                words[cursor],
                words[cursor + 1],
                words[cursor + 2],
            ])
        {
            return false;
        }
        true
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> BoxBordersView<'_> {
        BoxBordersView(words.as_slice())
    }
}
