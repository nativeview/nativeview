//! [`RectShape`]: the `Copy` form of a rect-like [`BoxShape`] (the animatable form of corners),
//! and its fixed-size `nv.res.box_shape` encoding ([`RectShapeWords`]) for publish-time
//! overrides.

use nativeview_store::{FlatResource, ValidatedWords};

use crate::shape::resource::{BoxShapeRes, BoxShapeView, push_coord, push_corner};
use crate::shape::types::{BoxShape, CornerKind, CornerSpec, DimCoord};

/// A rect-like [`BoxShape`] as plain `Copy` data: optional edge insets `[top, right, bottom,
/// left]` (`None` for a `Rect`) and four corners. The animatable form of `Rect`, `Inset` and
/// `Capsule`, and of a scalar `border_radius` + corner curve.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RectShape {
    /// Edge insets of an `Inset` (`None` for a `Rect`).
    pub insets: Option<[DimCoord; 4]>,
    /// Corners `[TL, TR, BR, BL]`.
    pub corners: [CornerSpec; 4],
}

impl RectShape {
    /// Four equal corners of `radius` px and `kind`.
    #[inline]
    pub fn uniform(radius: f32, kind: CornerKind) -> Self {
        Self { insets: None, corners: [CornerSpec::new(radius.max(0.0), kind); 4] }
    }

    /// The rect-like form of `shape` (`Capsule` becomes round corners of half the shorter side);
    /// `None` for polygons, circles, ellipses, paths and `BoxShape::None`.
    #[inline]
    pub fn of(shape: &BoxShape) -> Option<Self> {
        match *shape {
            BoxShape::Rect { corners } => Some(Self { insets: None, corners }),
            BoxShape::Inset { top, right, bottom, left, corners } => {
                Some(Self { insets: Some([top, right, bottom, left]), corners })
            }
            BoxShape::Capsule => Some(Self { insets: None, corners: [CornerSpec::round(DimCoord::frac(0.5)); 4] }),
            _ => None,
        }
    }

    /// Zero-copy counterpart of [`Self::of`].
    #[inline]
    pub fn of_view(view: BoxShapeView<'_>) -> Option<Self> {
        match view {
            BoxShapeView::Rect { corners } => Some(Self { insets: None, corners }),
            BoxShapeView::Inset { top, right, bottom, left, corners } => {
                Some(Self { insets: Some([top, right, bottom, left]), corners })
            }
            BoxShapeView::Capsule => Some(Self::of(&BoxShape::Capsule)?),
            _ => None,
        }
    }

    /// The shape `t` of the way from `self` to `to`: insets (from zero for a `Rect`) and every
    /// corner ([`CornerSpec::lerp`]) interpolate; the result has insets when either end does.
    #[inline]
    pub fn lerp(self, to: Self, t: f32) -> Self {
        let t = if t.is_nan() { 0.0 } else { t };
        let corners = core::array::from_fn(|i| self.corners[i].lerp(to.corners[i], t));
        let insets = match (self.insets, to.insets) {
            (None, None) => None,
            (a, b) => {
                let (a, b) = (a.unwrap_or([DimCoord::ZERO; 4]), b.unwrap_or([DimCoord::ZERO; 4]));
                Some(core::array::from_fn(|i| a[i].lerp(b[i], t)))
            }
        };
        Self { insets, corners }
    }

    /// The [`BoxShape`] (`Rect` or `Inset`) of `self`.
    #[inline]
    pub fn to_box_shape(self) -> BoxShape {
        match self.insets {
            None => BoxShape::Rect { corners: self.corners },
            Some([top, right, bottom, left]) => BoxShape::Inset { top, right, bottom, left, corners: self.corners },
        }
    }
}

/// Maximum `nv.res.box_shape` words of a rect-like shape (an `Inset`: tag, 4 insets, 4 corners).
pub const RECT_SHAPE_WORDS: usize = 25;

/// Fixed buffer holding the `nv.res.box_shape` words of one [`RectShape`] without allocating.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RectShapeWords {
    /// Encoded words; only `words[..len]` are meaningful.
    pub words: [u32; RECT_SHAPE_WORDS],
    /// Number of valid words (`0` = invalid shape).
    pub len: u32,
}

impl WordSink for RectShapeWords {
    #[inline]
    fn push(&mut self, w: u32) {
        if let Some(slot) = self.words.get_mut(self.len as usize) {
            *slot = w;
            self.len += 1;
        }
    }
}

impl RectShapeWords {
    /// The valid words.
    #[inline]
    pub fn as_slice(&self) -> &[u32] {
        &self.words[..(self.len as usize).min(RECT_SHAPE_WORDS)]
    }
}

impl RectShape {
    /// The `nv.res.box_shape` words of `self` (`len == 0` for non-finite or negative values).
    pub fn to_words(&self) -> RectShapeWords {
        let mut out = RectShapeWords { words: [0; RECT_SHAPE_WORDS], len: 0 };
        if !write_rect_like(&mut out, self.insets, &self.corners) {
            out.len = 0;
        }
        out
    }

    /// Decodes and validates `nv.res.box_shape` words; `None` unless they hold a rect-like shape.
    pub fn from_words(words: &[u32]) -> Option<Self> {
        Self::of_view(BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(words)?))
    }
}

/// Destination of encoded shape words: a growable `Vec` or a fixed
/// [`crate::shape::RectShapeWords`] buffer.
pub(crate) trait WordSink {
    fn push(&mut self, w: u32);
}

impl WordSink for Vec<u32> {
    #[inline]
    fn push(&mut self, w: u32) {
        Vec::push(self, w);
    }
}

/// Encodes a `Rect` (`insets == None`) or `Inset`; `false` on non-finite or negative values.
pub(crate) fn write_rect_like(out: &mut impl WordSink, insets: Option<[DimCoord; 4]>, corners: &[CornerSpec; 4]) -> bool {
    match insets {
        None => out.push(crate::shape::resource::TAG_RECT),
        Some(edges) => {
            if !edges.iter().all(|e| e.is_finite()) {
                return false;
            }
            out.push(crate::shape::resource::TAG_INSET);
            for e in edges {
                push_coord(out, e);
            }
        }
    }
    corners.iter().all(|&c| push_corner(out, c))
}
