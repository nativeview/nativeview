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

    /// The [`BoxShape`] (`Rect` or `Inset`) of `self`.
    #[inline]
    pub fn to_box_shape(self) -> BoxShape {
        match self.insets {
            None => BoxShape::Rect { corners: self.corners },
            Some([top, right, bottom, left]) => BoxShape::Inset { top, right, bottom, left, corners: self.corners },
        }
    }

    /// Mirrors logical `[SS, SE, EE, ES]` corners horizontally into physical `[TL, TR, BR, BL]`
    /// under RTL (`TL <-> TR`, `BL <-> BR`).
    #[inline]
    pub fn mirror_rtl(&mut self) {
        self.corners.swap(0, 1);
        self.corners.swap(2, 3);
    }

    /// Dynamically resolves a composable [`RectShape`] from scalar `Visual` corner properties
    /// (`border_radius`, `corner_shape`, `corner_curve`, `corners_logical`) and an optional
    /// authored `BoxShapeView`, honoring `is_rtl`.
    ///
    /// Returns `Some(rect)` when a synthesized or modified `Rect`/`Inset` shape is required;
    /// returns `None` when the authored `base_shape` (if any) or plain scalar `border_radius` +
    /// `corner_curve` stands unmodified. Zero heap allocations.
    #[inline]
    pub fn resolve_composed(
        border_radius: f32,
        corner_shape: crate::tables::CornerShapeKind,
        corner_curve: crate::tables::CornerCurve,
        corners_logical: bool,
        is_rtl: bool,
        base_shape: Option<BoxShapeView<'_>>,
    ) -> Option<Self> {
        use crate::tables::CornerShapeKind;

        match base_shape {
            Some(view @ (BoxShapeView::Rect { .. } | BoxShapeView::Inset { .. })) => {
                let mut rect = Self::of_view(view)?;
                let mut modified = false;
                if corner_shape == CornerShapeKind::Square {
                    for c in &mut rect.corners {
                        c.radius = DimCoord::ZERO;
                        c.kind = CornerKind::Round;
                    }
                    modified = true;
                } else if corner_shape != CornerShapeKind::Round {
                    let kind = corner_shape.to_corner_kind();
                    for c in &mut rect.corners {
                        c.kind = kind;
                    }
                    modified = true;
                } else if corner_curve == crate::tables::CornerCurve::Continuous {
                    for c in &mut rect.corners {
                        if c.kind == CornerKind::Round {
                            c.kind = CornerKind::Squircle;
                            modified = true;
                        }
                    }
                }
                if corners_logical && is_rtl {
                    rect.mirror_rtl();
                    modified = true;
                }
                modified.then_some(rect)
            }
            Some(BoxShapeView::None) | None => {
                let r = if border_radius.is_finite() && border_radius > 0.0 {
                    border_radius
                } else {
                    0.0
                };
                match corner_shape {
                    CornerShapeKind::Round => {
                        let _ = corner_curve;
                        None
                    }
                    CornerShapeKind::Square => {
                        // Zeroes out any radius into a sharp rect.
                        (r > 0.0).then(|| Self::uniform(0.0, CornerKind::Round))
                    }
                    CornerShapeKind::Squircle
                    | CornerShapeKind::Bevel
                    | CornerShapeKind::Scoop
                    | CornerShapeKind::Notch => {
                        (r > 0.0).then(|| Self::uniform(r, corner_shape.to_corner_kind()))
                    }
                }
            }
            // Non-rect shapes (`Capsule`, `Circle`, `Ellipse`, `RoundedPolygon`, `Path`) are
            // unaffected by uniform `corner_shape` or logical corner mirroring.
            Some(_) => None,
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
