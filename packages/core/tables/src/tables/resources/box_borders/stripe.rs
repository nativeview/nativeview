//! Compact 2-word accent edge stripe types ([`EdgeStripeSide`], [`EdgeStripe`],
//! [`ResolvedEdgeStripe`]) carried in the optional trailing 2-word section of `nv.res.box_borders`.

use nativeview_abi::runtime::{
    NV_BOX_BORDERS_STRIPE_SEM_MASK, NV_BOX_BORDERS_STRIPE_SEM_NONE,
    NV_BOX_BORDERS_STRIPE_SEM_SHIFT, NV_BOX_BORDERS_STRIPE_SIDE_MASK,
    NV_BOX_BORDERS_STRIPE_SIDE_SHIFT, NV_BOX_BORDERS_STRIPE_USED_MASK,
    NV_BOX_BORDERS_STRIPE_WIDTH_MASK, NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT,
    NV_EDGE_STRIPE_SIDE_BOTTOM, NV_EDGE_STRIPE_SIDE_END, NV_EDGE_STRIPE_SIDE_LEFT,
    NV_EDGE_STRIPE_SIDE_MAX, NV_EDGE_STRIPE_SIDE_RIGHT, NV_EDGE_STRIPE_SIDE_START,
    NV_EDGE_STRIPE_SIDE_TOP,
};
use nativeview_abi::{ColorRgba, SemanticColor, SEMANTIC_COLOR_COUNT};
use nativeview_store::Rgba;

use super::{sanitize_non_neg, BoxBorders};

/// Which box edge carries a layout-neutral accent [`EdgeStripe`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
pub enum EdgeStripeSide {
    /// Physical top edge (`0`).
    #[default]
    Top = 0,
    /// Physical right edge (`1`).
    Right = 1,
    /// Physical bottom edge (`2`).
    Bottom = 2,
    /// Physical left edge (`3`).
    Left = 3,
    /// Logical inline-start edge (`4`: physical Left in LTR, physical Right in RTL).
    Start = 4,
    /// Logical inline-end edge (`5`: physical Right in LTR, physical Left in RTL).
    End = 5,
}

const _: () = {
    assert!(EdgeStripeSide::Top as u32 == NV_EDGE_STRIPE_SIDE_TOP);
    assert!(EdgeStripeSide::Right as u32 == NV_EDGE_STRIPE_SIDE_RIGHT);
    assert!(EdgeStripeSide::Bottom as u32 == NV_EDGE_STRIPE_SIDE_BOTTOM);
    assert!(EdgeStripeSide::Left as u32 == NV_EDGE_STRIPE_SIDE_LEFT);
    assert!(EdgeStripeSide::Start as u32 == NV_EDGE_STRIPE_SIDE_START);
    assert!(EdgeStripeSide::End as u32 == NV_EDGE_STRIPE_SIDE_END);
};

impl EdgeStripeSide {
    /// Decodes a raw wire discriminant (`0..=5`) into an [`EdgeStripeSide`].
    #[inline(always)]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            NV_EDGE_STRIPE_SIDE_TOP => Some(Self::Top),
            NV_EDGE_STRIPE_SIDE_RIGHT => Some(Self::Right),
            NV_EDGE_STRIPE_SIDE_BOTTOM => Some(Self::Bottom),
            NV_EDGE_STRIPE_SIDE_LEFT => Some(Self::Left),
            NV_EDGE_STRIPE_SIDE_START => Some(Self::Start),
            NV_EDGE_STRIPE_SIDE_END => Some(Self::End),
            _ => None,
        }
    }

    /// Resolves this side to a physical edge index (`0=Top, 1=Right, 2=Bottom, 3=Left`) for `is_rtl`.
    #[inline(always)]
    pub const fn to_physical(self, is_rtl: bool) -> u8 {
        match self {
            Self::Top => 0,
            Self::Right => 1,
            Self::Bottom => 2,
            Self::Left => 3,
            Self::Start => if is_rtl { 1 } else { 3 },
            Self::End => if is_rtl { 3 } else { 1 },
        }
    }
}

/// Compact layout-neutral accent edge stripe carried optionally in the trailing 2 words of
/// `nv.res.box_borders`.
///
/// Paints flush inside the box's outer contour on one edge without shifting layout or colliding
/// with full per-side CSS borders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeStripe {
    /// Target physical or logical box edge (`Top, Right, Bottom, Left, Start, End`).
    pub side: EdgeStripeSide,
    /// Stripe thickness in logical pixels (encoded in `0.01 px` units, `0.01..=655.35`).
    pub width: f32,
    /// Concrete RGBA color (used directly when `semantic_role` is `None`, or as fallback).
    pub color: Rgba,
    /// Optional built-in [`SemanticColor`] role index (`0..SEMANTIC_COLOR_COUNT`).
    pub semantic_role: Option<u8>,
}

/// Fully resolved physical accent edge stripe (`side: 0=Top, 1=Right, 2=Bottom, 3=Left`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedEdgeStripe {
    /// Physical box edge index (`0=Top, 1=Right, 2=Bottom, 3=Left`).
    pub side: u8,
    /// Effective stripe thickness in logical pixels (`> 0.0`).
    pub width: f32,
    /// Resolved RGBA stripe color.
    pub color: Rgba,
}

impl ResolvedEdgeStripe {
    /// Returns `true` when this stripe has positive width and non-zero alpha.
    #[inline(always)]
    pub const fn is_visible(self) -> bool {
        self.side < 4 && self.width > 0.0 && self.color.a() > 0
    }
}

impl EdgeStripe {
    /// Default concrete fallback stripe color (`#2563EB`, primary blue) used when a stripe is
    /// authored without an explicit color or before palette resolution.
    pub const DEFAULT_COLOR: Rgba = Rgba::new(37, 99, 235, 255);

    /// Constructs a concrete-color [`EdgeStripe`] with sanitized non-negative width.
    #[inline]
    #[must_use]
    pub const fn new(side: EdgeStripeSide, width: f32, color: Rgba) -> Self {
        Self {
            side,
            width: if width.is_finite() && width > 0.0 { width } else { 0.0 },
            color,
            semantic_role: None,
        }
    }

    /// Constructs a semantic-color [`EdgeStripe`] bound to `role` with fallback `color`.
    #[inline]
    #[must_use]
    pub const fn semantic(
        side: EdgeStripeSide,
        width: f32,
        fallback: Rgba,
        role: SemanticColor,
    ) -> Self {
        Self {
            side,
            width: if width.is_finite() && width > 0.0 { width } else { 0.0 },
            color: fallback,
            semantic_role: Some(role.index() as u8),
        }
    }

    /// Quantizes `self.width` to `0.01 px` wire units (`0` when non-positive or non-finite;
    /// clamps strictly positive finite widths to `1..=65535`).
    #[inline]
    pub fn width_hundredths(self) -> u16 {
        if !self.width.is_finite() || self.width <= 0.0 {
            return 0;
        }
        let scaled = (self.width * 100.0).round();
        if !scaled.is_finite() || scaled <= 0.0 {
            1
        } else if scaled >= f32::from(u16::MAX) {
            u16::MAX
        } else {
            (scaled as u16).max(1)
        }
    }

    /// Returns `true` when this stripe has a wire-valid positive width and valid optional role.
    #[inline]
    pub fn is_wire_valid(self) -> bool {
        self.width_hundredths() > 0
            && self
                .semantic_role
                .is_none_or(|r| usize::from(r) < SEMANTIC_COLOR_COUNT)
    }

    /// Encodes a validated stripe into its canonical 2-word wire payload `[rgba, meta]`.
    #[inline]
    pub(super) fn encode_words(self) -> [u32; 2] {
        let side = self.side as u32;
        let sem = match self.semantic_role {
            Some(r) if usize::from(r) < SEMANTIC_COLOR_COUNT => u32::from(r),
            _ => NV_BOX_BORDERS_STRIPE_SEM_NONE,
        };
        let wh = u32::from(self.width_hundredths());
        let meta = (side << NV_BOX_BORDERS_STRIPE_SIDE_SHIFT)
            | (sem << NV_BOX_BORDERS_STRIPE_SEM_SHIFT)
            | (wh << NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT);
        [self.color.0, meta]
    }

    /// Strictly validates two wire words `[rgba, meta]` for `nv.res.box_borders`.
    #[inline]
    pub(super) fn validate_words(words: &[u32; 2]) -> bool {
        let meta = words[1];
        if (meta & !NV_BOX_BORDERS_STRIPE_USED_MASK) != 0 {
            return false;
        }
        let side = (meta >> NV_BOX_BORDERS_STRIPE_SIDE_SHIFT) & NV_BOX_BORDERS_STRIPE_SIDE_MASK;
        if side > NV_EDGE_STRIPE_SIDE_MAX {
            return false;
        }
        let sem = (meta >> NV_BOX_BORDERS_STRIPE_SEM_SHIFT) & NV_BOX_BORDERS_STRIPE_SEM_MASK;
        if sem != NV_BOX_BORDERS_STRIPE_SEM_NONE && (sem as usize) >= SEMANTIC_COLOR_COUNT {
            return false;
        }
        let wh = (meta >> NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT) & NV_BOX_BORDERS_STRIPE_WIDTH_MASK;
        wh > 0
    }

    /// Decodes two already-validated wire words `[rgba, meta]`.
    #[inline]
    pub(super) fn from_valid_words(words: &[u32; 2]) -> Self {
        let meta = words[1];
        let side_raw = (meta >> NV_BOX_BORDERS_STRIPE_SIDE_SHIFT) & NV_BOX_BORDERS_STRIPE_SIDE_MASK;
        let side = EdgeStripeSide::from_raw(side_raw).unwrap_or(EdgeStripeSide::Top);
        let sem_raw = (meta >> NV_BOX_BORDERS_STRIPE_SEM_SHIFT) & NV_BOX_BORDERS_STRIPE_SEM_MASK;
        let semantic_role = (sem_raw != NV_BOX_BORDERS_STRIPE_SEM_NONE
            && (sem_raw as usize) < SEMANTIC_COLOR_COUNT)
            .then_some(sem_raw as u8);
        let wh = (meta >> NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT) & NV_BOX_BORDERS_STRIPE_WIDTH_MASK;
        Self {
            side,
            width: f32::from(wh as u16) / 100.0,
            color: Rgba(words[0]),
            semantic_role,
        }
    }

    /// Resolves `self` into a physical [`ResolvedEdgeStripe`] against `is_rtl` and `palette`.
    /// Returns `None` when the width is non-positive/invalid or the resolved color is fully
    /// transparent (`alpha == 0`).
    #[inline]
    pub fn resolve(
        self,
        is_rtl: bool,
        palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    ) -> Option<ResolvedEdgeStripe> {
        let wh = self.width_hundredths();
        if wh == 0 {
            return None;
        }
        let color = self
            .semantic_role
            .and_then(|r| palette.and_then(|p| p.get(usize::from(r)).copied()))
            .map_or(self.color, Rgba::from);
        if color.a() == 0 {
            return None;
        }
        Some(ResolvedEdgeStripe {
            side: self.side.to_physical(is_rtl),
            width: f32::from(wh) / 100.0,
            color,
        })
    }
}

impl BoxBorders {
    /// Default concrete fallback stripe color (`#2563EB`) matching [`EdgeStripe::DEFAULT_COLOR`].
    pub const DEFAULT_STRIPE_COLOR: Rgba = EdgeStripe::DEFAULT_COLOR;

    /// Returns `true` when a wire-valid accent [`EdgeStripe`] is attached.
    #[inline]
    pub fn has_stripe(&self) -> bool {
        self.stripe.is_some_and(EdgeStripe::is_wire_valid)
    }

    /// Returns `true` when any border, ring, or stripe color channel carries a live semantic role.
    #[inline]
    pub fn has_any_semantic_binding(&self) -> bool {
        self.has_semantic_slots()
            || self
                .stripe
                .is_some_and(|s| s.is_wire_valid() && s.semantic_role.is_some())
    }

    /// Attaches an accent [`EdgeStripe`], sanitizing its width. Non-positive or non-finite widths
    /// clear `self.stripe` to `None`.
    #[inline]
    pub fn set_stripe(&mut self, stripe: EdgeStripe) {
        let clean = EdgeStripe {
            side: stripe.side,
            width: sanitize_non_neg(stripe.width),
            color: stripe.color,
            semantic_role: stripe
                .semantic_role
                .filter(|&r| usize::from(r) < SEMANTIC_COLOR_COUNT),
        };
        self.stripe = clean.is_wire_valid().then_some(clean);
    }

    /// Clears any attached accent [`EdgeStripe`].
    #[inline]
    pub fn clear_stripe(&mut self) {
        self.stripe = None;
    }
}
