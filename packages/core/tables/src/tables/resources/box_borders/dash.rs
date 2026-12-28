//! Custom border dash pattern types ([`StrokeCap`], [`DashAlign`], [`DashPattern`]) carried in
//! the optional trailing 3-word section of `nv.res.box_borders`.

use nativeview_abi::{
    finite_non_neg_f32, NV_BOX_BORDERS_DASH_ALIGN_MASK, NV_BOX_BORDERS_DASH_ALIGN_SHIFT,
    NV_BOX_BORDERS_DASH_CAP_MASK, NV_DASH_ALIGN_EVEN, NV_DASH_ALIGN_MAX, NV_DASH_ALIGN_RAW,
    NV_STROKE_CAP_BUTT, NV_STROKE_CAP_MAX, NV_STROKE_CAP_ROUND, NV_STROKE_CAP_SQUARE,
};

/// Line-cap style applied to each dash segment of a dashed or dotted border stroke.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
pub enum StrokeCap {
    /// Flat cap terminating exactly at each dash endpoint (`butt`, default).
    #[default]
    Butt = 0,
    /// Semicircular cap extending by half the stroke width past each dash endpoint (`round`).
    Round = 1,
    /// Projecting square cap extending by half the stroke width past each dash endpoint (`square`).
    Square = 2,
}

/// How a dash pattern distributes along a closed border perimeter.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
pub enum DashAlign {
    /// Repeat raw `(on, off)` intervals starting from the path origin (default).
    #[default]
    Raw = 0,
    /// Scale the dash period slightly so an integer number of dashes fits evenly around the
    /// closed perimeter with zero seam collision.
    Even = 1,
}

/// Custom visual dash geometry carried optionally in the trailing 3 words of `nv.res.box_borders`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DashPattern {
    /// Visual dash ("ink") length in logical pixels (`>= 0.0`, finite).
    pub on: f32,
    /// Visual gap length in logical pixels (`>= 0.0`, finite).
    pub off: f32,
    /// Stroke endcap style applied to each dash.
    pub cap: StrokeCap,
    /// Perimeter distribution mode (`Raw` vs `Even`).
    pub align: DashAlign,
}

const _: () = {
    assert!(StrokeCap::Butt as u32 == NV_STROKE_CAP_BUTT);
    assert!(StrokeCap::Round as u32 == NV_STROKE_CAP_ROUND);
    assert!(StrokeCap::Square as u32 == NV_STROKE_CAP_SQUARE);
    assert!(DashAlign::Raw as u32 == NV_DASH_ALIGN_RAW);
    assert!(DashAlign::Even as u32 == NV_DASH_ALIGN_EVEN);
};

impl DashPattern {
    /// Constructs a butt-capped, raw-aligned dash pattern with sanitized non-negative lengths.
    #[inline]
    #[must_use]
    pub const fn new(on: f32, off: f32) -> Self {
        Self {
            on: finite_non_neg_f32(on),
            off: finite_non_neg_f32(off),
            cap: StrokeCap::Butt,
            align: DashAlign::Raw,
        }
    }

    /// Sets the stroke endcap style (`Butt`, `Round`, or `Square`).
    #[inline]
    #[must_use]
    pub const fn cap(mut self, cap: StrokeCap) -> Self {
        self.cap = cap;
        self
    }

    /// Uses semicircular round endcaps (`StrokeCap::Round`).
    #[inline]
    #[must_use]
    pub const fn round_caps(mut self) -> Self {
        self.cap = StrokeCap::Round;
        self
    }

    /// Distributes dashes evenly around closed perimeters (`DashAlign::Even`).
    #[inline]
    #[must_use]
    pub const fn even(mut self) -> Self {
        self.align = DashAlign::Even;
        self
    }

    /// Shorthand for `DashPattern::new(on, off).round_caps().even()`.
    #[inline]
    #[must_use]
    pub const fn rounded_even(on: f32, off: f32) -> Self {
        Self::new(on, off).round_caps().even()
    }

    /// Returns `true` when `on` and `off` are finite, non-negative, and have a finite positive period.
    #[inline]
    pub(super) const fn is_wire_valid(self) -> bool {
        self.on.is_finite()
            && self.on >= 0.0
            && self.off.is_finite()
            && self.off >= 0.0
            && (self.on + self.off).is_finite()
            && (self.on + self.off) > 0.0
    }

    /// Packs `(cap, align)` into the canonical dash metadata word (`bits 0..3`; upper bits `0`).
    #[inline]
    pub(super) const fn meta_word(self) -> u32 {
        (self.cap as u32) | ((self.align as u32) << NV_BOX_BORDERS_DASH_ALIGN_SHIFT)
    }

    /// Strictly validates three wire words `[on, off, meta]` for `nv.res.box_borders`.
    #[inline]
    pub(super) fn validate_words(words: &[u32; 3]) -> bool {
        let neg_zero = (-0.0f32).to_bits();
        if words[0] == neg_zero || words[1] == neg_zero {
            return false;
        }
        let on = f32::from_bits(words[0]);
        let off = f32::from_bits(words[1]);
        if !on.is_finite() || on < 0.0 || !off.is_finite() || off < 0.0 {
            return false;
        }
        let period = on + off;
        if !period.is_finite() || period <= 0.0 {
            return false;
        }
        let meta = words[2];
        let used_mask = NV_BOX_BORDERS_DASH_CAP_MASK
            | (NV_BOX_BORDERS_DASH_ALIGN_MASK << NV_BOX_BORDERS_DASH_ALIGN_SHIFT);
        if (meta & !used_mask) != 0 {
            return false;
        }
        let cap = meta & NV_BOX_BORDERS_DASH_CAP_MASK;
        let align = (meta >> NV_BOX_BORDERS_DASH_ALIGN_SHIFT) & NV_BOX_BORDERS_DASH_ALIGN_MASK;
        cap <= NV_STROKE_CAP_MAX && align <= NV_DASH_ALIGN_MAX
    }

    /// Decodes three already-validated wire words `[on, off, meta]`.
    #[inline]
    pub(super) fn from_valid_words(words: &[u32; 3]) -> Self {
        let meta = words[2];
        let cap = match meta & NV_BOX_BORDERS_DASH_CAP_MASK {
            NV_STROKE_CAP_ROUND => StrokeCap::Round,
            NV_STROKE_CAP_SQUARE => StrokeCap::Square,
            _ => StrokeCap::Butt,
        };
        let align = match (meta >> NV_BOX_BORDERS_DASH_ALIGN_SHIFT) & NV_BOX_BORDERS_DASH_ALIGN_MASK
        {
            NV_DASH_ALIGN_EVEN => DashAlign::Even,
            _ => DashAlign::Raw,
        };
        Self {
            on: f32::from_bits(words[0]),
            off: f32::from_bits(words[1]),
            cap,
            align,
        }
    }
}
