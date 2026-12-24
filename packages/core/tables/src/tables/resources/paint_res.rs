//! Flat `FlatResource` implementations for [`BoxShadows`] and [`BackgroundFillRes`], with
//! zero-copy borrowed views over `ResourceStore`'s `u32` slab.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, Key64};
use nativeview_codec::{
    FlatRecordDesc, FlatRecordField, FlatRecordList, FlatRecordRules, FlatRecordShape, FlatRecordTail,
    FloatConstraint, flat_record_words,
};
use nativeview_store::{FlatResource, FlatStrideList, Rgba, ValidatedWords, words_as_le_bytes};

use crate::paint::{
    stops_are_normalized, BackgroundFill, ConicGradient, GradientStop, LinearGradient,
    RadialGradient,
};
use crate::tables::box_shadow::BoxShadow;
use crate::wide_color::{ColorSpace, WideColor};

use super::MAX_ITEMS;

// ---------------------------------------------------------------------------------------------
// BoxShadows (6 words/shadow)
// ---------------------------------------------------------------------------------------------

/// Offsets and spread are read within this distance, blur radii up to [`MAX_BLUR`]: an authored
/// `blur(1e6)` stays a small finite raster on every host.
const MAX_REACH: f64 = 4096.0;
const MAX_BLUR: f64 = 256.0;

const fn reach(name: &'static str) -> FlatRecordField {
    FlatRecordField::f32(name, FloatConstraint::Finite).clamped(-MAX_REACH, MAX_REACH)
}

/// Words of one shadow, in [`BoxShadow`] order.
const SHADOW: [FlatRecordField; 6] = [
    reach("offset_x"),
    reach("offset_y"),
    FlatRecordField::f32("blur_radius", FloatConstraint::NonNegative).clamped(0.0, MAX_BLUR),
    reach("spread_radius"),
    FlatRecordField::color("color"),
    FlatRecordField::flag("inset"),
];
const SHADOW_STRIDE: usize = flat_record_words(&SHADOW);

/// Layout and rules of `nv.res.box_shadows`: the source of [`BoxShadows::validate`], of
/// [`BoxShadowsView::get`]'s bounds and of every host's generated reader.
pub const BOX_SHADOWS_RECORD: FlatRecordDesc = FlatRecordDesc {
    name: "BoxShadows",
    kind_name: "nv.res.box_shadows",
    header: None,
    shapes: &[FlatRecordShape {
        name: "Shadows",
        tag: 0,
        fields: &[FlatRecordField::u32_in("shadow_count", 0, MAX_ITEMS as u32)],
        tail: FlatRecordTail::List(FlatRecordList {
            name: "shadow",
            item: "BoxShadow",
            count: "shadow_count",
            offset: None,
            fields: &SHADOW,
        }),
    }],
    host_encoder: true,
};
static BOX_SHADOWS_RULES: FlatRecordRules = BOX_SHADOWS_RECORD.rules();

/// Owned ordered list of [`BoxShadow`]s stored as a flat `FlatResource`.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxShadows(pub Arc<[BoxShadow]>);

impl BoxShadows {
    /// Wraps a sequence of [`BoxShadow`] entries in a [`BoxShadows`] resource.
    pub fn new(shadows: impl Into<Arc<[BoxShadow]>>) -> Self {
        Self(shadows.into())
    }
}

/// Zero-copy borrowed view over flat [`BoxShadows`] words (`[count, (ox,oy,blur,spread,rgba,inset)*]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoxShadowsView<'a>(&'a [u32]);

impl<'a> BoxShadowsView<'a> {
    /// Returns the number of shadows in this view.
    #[inline(always)]
    pub const fn len(self) -> usize {
        FlatStrideList::<SHADOW_STRIDE>::len(self.0)
    }

    /// Returns `true` when this view contains no shadows.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Decodes the [`BoxShadow`] at `index` with every length within the bounds of
    /// [`BOX_SHADOWS_RECORD`], or `None` if out of bounds.
    #[inline]
    pub fn get(self, index: usize) -> Option<BoxShadow> {
        let w = FlatStrideList::<SHADOW_STRIDE>::get(self.0, index)?;
        Some(BoxShadow {
            offset_x: SHADOW[0].read_f32(w[0]),
            offset_y: SHADOW[1].read_f32(w[1]),
            blur_radius: SHADOW[2].read_f32(w[2]),
            spread_radius: SHADOW[3].read_f32(w[3]),
            color: Rgba(w[4]),
            inset: w[5] != 0,
        })
    }

    /// Returns a zero-allocation iterator over every [`BoxShadow`] in this view.
    #[inline]
    pub fn iter(self) -> BoxShadowsIter<'a> {
        super::IndexedViewIter::new(self)
    }
}

impl super::IndexedView for BoxShadowsView<'_> {
    type Item = BoxShadow;
    #[inline]
    fn view_len(self) -> usize { self.len() }
    #[inline]
    fn view_get(self, index: usize) -> Option<Self::Item> { self.get(index) }
}

/// Zero-alloc `ExactSizeIterator` over [`BoxShadow`]s in a [`BoxShadowsView`].
pub type BoxShadowsIter<'a> = super::IndexedViewIter<BoxShadowsView<'a>>;

impl FlatResource for BoxShadows {
    const KIND: Key64 = Key64::of(BOX_SHADOWS_RECORD.kind_name);
    type View<'a> = BoxShadowsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        let ok = FlatStrideList::<SHADOW_STRIDE>::write(out, &self.0, MAX_ITEMS, |s| {
            let words = [
                s.offset_x.to_bits(),
                s.offset_y.to_bits(),
                s.blur_radius.to_bits(),
                s.spread_radius.to_bits(),
                s.color.0,
                u32::from(s.inset),
            ];
            SHADOW.iter().zip(words).all(|(f, w)| f.accepts(w)).then_some(words)
        });
        if ok {
            debug_assert!(Self::validate(&out[start..]));
        }
        ok
    }

    fn validate(words: &[u32]) -> bool {
        BOX_SHADOWS_RULES.accept(words, words_as_le_bytes)
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> BoxShadowsView<'_> {
        BoxShadowsView(words.as_slice())
    }
}

// ---------------------------------------------------------------------------------------------
// BackgroundFillRes
// ---------------------------------------------------------------------------------------------

/// Owned [`BackgroundFill`] wrapper stored as a flat `FlatResource`.
#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundFillRes(pub BackgroundFill);

/// Zero-copy borrowed view over flat gradient stops (`[(offset_bits, color_u32)*]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GradientStopsView<'a>(pub(super) &'a [u32]);

impl<'a> GradientStopsView<'a> {
    /// Returns the number of gradient color stops in this view.
    #[inline(always)]
    pub const fn len(self) -> usize {
        self.0.len() / 2
    }

    /// Returns `true` when this view contains no gradient stops.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Decodes the [`GradientStop`] at `index`, or `None` if out of bounds.
    #[inline]
    pub fn get(self, index: usize) -> Option<GradientStop> {
        let b = index.checked_mul(2)?;
        let off = *self.0.get(b)?;
        let col = *self.0.get(b + 1)?;
        Some(GradientStop {
            offset: f32::from_bits(off),
            color: ColorRgba::from_u32(col),
        })
    }

    /// Returns a zero-allocation iterator over every [`GradientStop`] in this view.
    #[inline]
    pub fn iter(self) -> GradientStopsIter<'a> {
        super::IndexedViewIter::new(self)
    }

    /// Collects all gradient stops into an owned `Vec`.
    pub fn to_vec(self) -> Vec<GradientStop> {
        self.iter().collect()
    }
}

impl super::IndexedView for GradientStopsView<'_> {
    type Item = GradientStop;
    #[inline]
    fn view_len(self) -> usize { self.len() }
    #[inline]
    fn view_get(self, index: usize) -> Option<Self::Item> { self.get(index) }
}

/// Zero-alloc `ExactSizeIterator` over [`GradientStop`]s in a [`GradientStopsView`].
pub type GradientStopsIter<'a> = super::IndexedViewIter<GradientStopsView<'a>>;

/// Zero-copy borrowed view over flat [`BackgroundFillRes`] words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackgroundFillView<'a> {
    /// Solid sRGB RGBA fill color.
    Solid(ColorRgba),
    /// Solid wide-gamut / HDR fill color (`DisplayP3`, `Rec2020`, `LinearSrgb`, `LinearDisplayP3`).
    WideSolid(WideColor),
    /// Linear gradient with clockwise angle in degrees and borrowed stops.
    Linear {
        /// Clockwise gradient direction angle in degrees (`180.0` = top to bottom).
        angle_deg: f32,
        /// Zero-copy view of color stops along the gradient line.
        stops: GradientStopsView<'a>,
    },
    /// Radial gradient with normalized center, radius, and borrowed stops.
    Radial {
        /// Normalized horizontal center (`0.0..=1.0`).
        center_x: f32,
        /// Normalized vertical center (`0.0..=1.0`).
        center_y: f32,
        /// Normalized radial extent relative to box dimensions.
        radius: f32,
        /// Zero-copy view of color stops from center outward.
        stops: GradientStopsView<'a>,
    },
    /// Conic (sweep) gradient with normalized center, clockwise start angle in radians, and stops.
    Conic {
        /// Normalized horizontal center (`0.0..=1.0`).
        center_x: f32,
        /// Normalized vertical center (`0.0..=1.0`).
        center_y: f32,
        /// Starting angle in radians clockwise from 12 o'clock.
        start_angle_rad: f32,
        /// Zero-copy view of color stops around the full `360°` sweep.
        stops: GradientStopsView<'a>,
    },
}

impl BackgroundFillView<'_> {
    /// Materializes an owned [`BackgroundFill`] when needed by retained paint lists.
    pub fn to_owned(self) -> BackgroundFill {
        match self {
            Self::Solid(c) => BackgroundFill::Solid(c),
            Self::WideSolid(c) => BackgroundFill::WideSolid(c),
            Self::Linear { angle_deg, stops } => {
                BackgroundFill::Linear(LinearGradient::new(angle_deg, stops.to_vec()))
            }
            Self::Radial {
                center_x,
                center_y,
                radius,
                stops,
            } => BackgroundFill::Radial(RadialGradient::new(
                center_x,
                center_y,
                radius,
                stops.to_vec(),
            )),
            Self::Conic {
                center_x,
                center_y,
                start_angle_rad,
                stops,
            } => BackgroundFill::Conic(ConicGradient::new(
                center_x,
                center_y,
                start_angle_rad,
                stops.to_vec(),
            )),
        }
    }

}

impl FlatResource for BackgroundFillRes {
    const KIND: Key64 = Key64::of("nv.res.background_fill");
    type View<'a> = BackgroundFillView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        match &self.0 {
            BackgroundFill::Solid(c) => {
                out.extend_from_slice(&[0, c.to_u32()]);
            }
            BackgroundFill::WideSolid(c) => {
                if !c.r.is_finite()
                    || !c.g.is_finite()
                    || !c.b.is_finite()
                    || !c.a.is_finite()
                    || !(0.0..=1.0).contains(&c.a)
                {
                    return false;
                }
                let canon = |v: f32| if v == 0.0 { 0.0f32.to_bits() } else { v.to_bits() };
                out.extend_from_slice(&[
                    3,
                    u32::from(c.space as u8),
                    canon(c.r),
                    canon(c.g),
                    canon(c.b),
                    canon(c.a),
                ]);
            }
            BackgroundFill::Linear(lg) => {
                if lg.stops.len() > MAX_ITEMS
                    || !lg.angle_deg.is_finite()
                    || !lg.stops.iter().all(|s| s.offset.is_finite())
                {
                    return false;
                }
                out.reserve(3 + lg.stops.len() * 2);
                out.push(1);
                out.push(lg.angle_deg.to_bits());
                out.push(lg.stops.len() as u32);
                for s in lg.stops.iter() {
                    out.push(s.offset.to_bits());
                    out.push(s.color.to_u32());
                }
            }
            BackgroundFill::Radial(rg) => {
                if rg.stops.len() > MAX_ITEMS
                    || !rg.center_x.is_finite()
                    || !rg.center_y.is_finite()
                    || !(rg.radius.is_finite() && rg.radius >= 0.0)
                    || !rg.stops.iter().all(|s| s.offset.is_finite())
                {
                    return false;
                }
                out.reserve(5 + rg.stops.len() * 2);
                out.push(2);
                out.push(rg.center_x.to_bits());
                out.push(rg.center_y.to_bits());
                out.push(rg.radius.to_bits());
                out.push(rg.stops.len() as u32);
                for s in rg.stops.iter() {
                    out.push(s.offset.to_bits());
                    out.push(s.color.to_u32());
                }
            }
            BackgroundFill::Conic(cg) => {
                if cg.stops.len() < 2
                    || cg.stops.len() > MAX_ITEMS
                    || !cg.center_x.is_finite()
                    || !cg.center_y.is_finite()
                    || !cg.start_angle_rad.is_finite()
                    || !stops_are_normalized(&cg.stops)
                {
                    return false;
                }
                out.reserve(5 + cg.stops.len() * 2);
                out.push(4);
                out.push(cg.center_x.to_bits());
                out.push(cg.center_y.to_bits());
                out.push(cg.start_angle_rad.to_bits());
                out.push(cg.stops.len() as u32);
                for s in cg.stops.iter() {
                    out.push(s.offset.to_bits());
                    out.push(s.color.to_u32());
                }
            }
        }
        debug_assert!(Self::validate(&out[start..]));
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&tag) = words.first() else {
            return false;
        };
        match tag {
            0 => words.len() == 2,
            1 => {
                let Some(&count_u32) = words.get(2) else {
                    return false;
                };
                let count = count_u32 as usize;
                count <= MAX_ITEMS
                    && count
                        .checked_mul(2)
                        .and_then(|n| n.checked_add(3))
                        .is_some_and(|exp| words.len() == exp)
                    && f32::from_bits(words[1]).is_finite()
                    && words[3..]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .all(|stop| f32::from_bits(stop[0]).is_finite())
            }
            2 => {
                let Some(&count_u32) = words.get(4) else {
                    return false;
                };
                let count = count_u32 as usize;
                let radius = f32::from_bits(words[3]);
                count <= MAX_ITEMS
                    && count
                        .checked_mul(2)
                        .and_then(|n| n.checked_add(5))
                        .is_some_and(|exp| words.len() == exp)
                    && f32::from_bits(words[1]).is_finite()
                    && f32::from_bits(words[2]).is_finite()
                    && radius.is_finite()
                    && radius >= 0.0
                    && words[5..]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .all(|stop| f32::from_bits(stop[0]).is_finite())
            }
            3 => {
                if words.len() != 6 || words[1] > u32::from(u8::MAX) {
                    return false;
                }
                let neg_zero = (-0.0f32).to_bits();
                let r = f32::from_bits(words[2]);
                let g = f32::from_bits(words[3]);
                let b = f32::from_bits(words[4]);
                let a = f32::from_bits(words[5]);
                ColorSpace::try_from_u8(words[1] as u8).is_some()
                    && words[2..6].iter().all(|&w| w != neg_zero)
                    && r.is_finite()
                    && g.is_finite()
                    && b.is_finite()
                    && a.is_finite()
                    && (0.0..=1.0).contains(&a)
            }
            4 => {
                let Some(&count_u32) = words.get(4) else {
                    return false;
                };
                let count = count_u32 as usize;
                if !(2..=MAX_ITEMS).contains(&count) {
                    return false;
                }
                if count
                    .checked_mul(2)
                    .and_then(|n| n.checked_add(5))
                    .is_none_or(|exp| words.len() != exp)
                {
                    return false;
                }
                if !f32::from_bits(words[1]).is_finite()
                    || !f32::from_bits(words[2]).is_finite()
                    || !f32::from_bits(words[3]).is_finite()
                {
                    return false;
                }
                let mut prev = 0.0f32;
                for stop in words[5..].as_chunks::<2>().0 {
                    let off = f32::from_bits(stop[0]);
                    if !off.is_finite() || !(prev..=1.0).contains(&off) {
                        return false;
                    }
                    prev = off;
                }
                true
            }
            _ => false,
        }
    }

    #[inline]
    fn view(words: ValidatedWords<'_, Self>) -> BackgroundFillView<'_> {
        let slice = words.as_slice();
        match slice.first().copied() {
            Some(0) => BackgroundFillView::Solid(ColorRgba::from_u32(
                slice.get(1).copied().unwrap_or(0),
            )),
            Some(1) => BackgroundFillView::Linear {
                angle_deg: f32::from_bits(slice.get(1).copied().unwrap_or(180.0f32.to_bits())),
                stops: GradientStopsView(slice.get(3..).unwrap_or(&[])),
            },
            Some(2) => BackgroundFillView::Radial {
                center_x: f32::from_bits(slice.get(1).copied().unwrap_or(0.5f32.to_bits())),
                center_y: f32::from_bits(slice.get(2).copied().unwrap_or(0.5f32.to_bits())),
                radius: f32::from_bits(slice.get(3).copied().unwrap_or(1.0f32.to_bits())),
                stops: GradientStopsView(slice.get(5..).unwrap_or(&[])),
            },
            Some(3) => BackgroundFillView::WideSolid(WideColor {
                r: f32::from_bits(slice.get(2).copied().unwrap_or(0)),
                g: f32::from_bits(slice.get(3).copied().unwrap_or(0)),
                b: f32::from_bits(slice.get(4).copied().unwrap_or(0)),
                a: f32::from_bits(slice.get(5).copied().unwrap_or(0)),
                space: slice
                    .get(1)
                    .and_then(|&w| u8::try_from(w).ok())
                    .and_then(ColorSpace::try_from_u8)
                    .unwrap_or(ColorSpace::Srgb),
            }),
            Some(4) => BackgroundFillView::Conic {
                center_x: f32::from_bits(slice.get(1).copied().unwrap_or(0.5f32.to_bits())),
                center_y: f32::from_bits(slice.get(2).copied().unwrap_or(0.5f32.to_bits())),
                start_angle_rad: f32::from_bits(slice.get(3).copied().unwrap_or(0.0f32.to_bits())),
                stops: GradientStopsView(slice.get(5..).unwrap_or(&[])),
            },
            _ => BackgroundFillView::Solid(ColorRgba::TRANSPARENT),
        }
    }
}
