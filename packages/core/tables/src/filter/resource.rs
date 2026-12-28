//! [`FilterListRes`] (`nv.res.filter_list`): the typed functions of a filter list followed by its
//! lowered stages, so the Web emits CSS from the functions and every other host reads the stages.
//!
//! Words: `[function count, stage count, stage offset, material hint]`, functions (tag + params: `1` value for
//! `blur`..`sepia`, `x, y, blur, spread, rgba` for `drop-shadow`, `20` values for a matrix, `x, y`
//! for dilate / erode, `angle, blur` for a directional blur), then the stages. [`FILTER_LIST_RECORD`]
//! describes everything but the functions, which only Rust reads.

use nativeview_abi::{
    Key64, NV_BLUR_MATERIAL_MAX, NV_FILTER_STAGE_BLUR, NV_FILTER_STAGE_DIRECTIONAL_BLUR,
    NV_FILTER_STAGE_DROP_SHADOW, NV_FILTER_STAGE_MATRIX, NV_FILTER_STAGE_MORPHOLOGY,
};
use nativeview_codec::{
    FlatRecordDesc, FlatRecordField, FlatRecordList, FlatRecordRules, FlatRecordShape, FlatRecordTail,
    FloatConstraint, flat_record_words,
};
use nativeview_store::{FlatResource, Rgba, ValidatedWords, words_as_le_bytes};

use super::{
    ColorMatrix, Filter, FilterKind, FilterList, FilterStage, FilterStages,
    MAX_FILTER_BLUR_SIGMA, MAX_FILTER_MORPHOLOGY_RADIUS,
};

const MAX: u32 = FilterList::CAPACITY as u32;

const FIXED: [FlatRecordField; 4] = [
    FlatRecordField::u32_in("function_count", 0, MAX).rust_only(),
    FlatRecordField::u32_in("stage_count", 0, MAX),
    FlatRecordField::u32("stage_offset"),
    FlatRecordField::u32_in("material_hint", 0, NV_BLUR_MATERIAL_MAX),
];
/// One stage: its `NV_FILTER_STAGE_*` kind, 20 parameters (unused ones are `0`), a color.
const STAGE_FIELDS: [FlatRecordField; 3] = [
    FlatRecordField::u32_in("kind", NV_FILTER_STAGE_BLUR, NV_FILTER_STAGE_DIRECTIONAL_BLUR),
    FlatRecordField::f32("f", FloatConstraint::Finite).array(20),
    FlatRecordField::color("color"),
];
const HEADER: usize = flat_record_words(&FIXED);
const STAGE: usize = flat_record_words(&STAGE_FIELDS);

/// Layout and rules of `nv.res.filter_list` without its functions: the source of
/// [`FilterListRes::validate`]'s stage checks and of every host's generated reader.
///
/// - `material_hint`: `NV_BLUR_MATERIAL_*`, so a host may show its own material for a backdrop.
/// - Stage parameters: blur `f0` = standard deviation; matrix `f0..f19` = row-major 4×5 on
///   unpremultiplied sRGB, bias in `0..=1`, output clamped; drop shadow `f0`, `f1` = offset, `f2` =
///   standard deviation, `f3` = spread, `color`; morphology `f0` = `0` dilate / `1` erode, `f1`,
///   `f2` = radii; directional blur `f0` = standard deviation, `f1` = degrees (`90`: vertical).
pub const FILTER_LIST_RECORD: FlatRecordDesc = FlatRecordDesc {
    name: "FilterList",
    kind_name: "nv.res.filter_list",
    header: None,
    shapes: &[FlatRecordShape {
        name: "Filters",
        tag: 0,
        fields: &FIXED,
        tail: FlatRecordTail::List(FlatRecordList {
            name: "stage",
            item: "FilterStage",
            count: "stage_count",
            offset: Some("stage_offset"),
            fields: &STAGE_FIELDS,
        }),
    }],
    host_encoder: false,
};
static RULES: FlatRecordRules = FILTER_LIST_RECORD.rules();

/// A filter list as a flat resource (`Visual::filter`, `Visual::backdrop_filter`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FilterListRes(pub FilterList);

/// Parameter words following a function's tag.
const fn param_words(kind: FilterKind) -> usize {
    match kind {
        FilterKind::DropShadow => 5,
        FilterKind::Matrix => 20,
        FilterKind::Dilate | FilterKind::Erode | FilterKind::DirectionalBlur => 2,
        _ => 1,
    }
}

impl FilterListRes {
    /// Maximum payload words (8 matrices and 8 stages).
    pub const MAX_WORDS: usize = HEADER + FilterList::CAPACITY * (21 + STAGE);

    /// Appends the encoding of `list` (sanitized) and its lowered stages to `out`. Zero
    /// allocations when `out` has [`Self::MAX_WORDS`] spare capacity.
    pub fn encode(list: &FilterList, out: &mut Vec<u32>) {
        let list = list.sanitized();
        let stages = list.lower();
        let start = out.len();
        out.extend_from_slice(&[
            list.len() as u32,
            stages.len() as u32,
            0,
            u32::from(list.material_hint()),
        ]);
        for f in list.as_slice() {
            out.push(f.kind().as_u32());
            match *f {
                Filter::Blur(v)
                | Filter::Brightness(v)
                | Filter::Contrast(v)
                | Filter::Grayscale(v)
                | Filter::HueRotate(v)
                | Filter::Invert(v)
                | Filter::Opacity(v)
                | Filter::Saturate(v)
                | Filter::Sepia(v) => out.push(v.to_bits()),
                Filter::DropShadow { x, y, blur, spread, color } => {
                    out.extend_from_slice(&[x.to_bits(), y.to_bits(), blur.to_bits(), spread.to_bits(), color.0]);
                }
                Filter::Matrix(m) => out.extend(m.0.iter().map(|v| v.to_bits())),
                Filter::Dilate { x, y } | Filter::Erode { x, y } => out.extend_from_slice(&[x.to_bits(), y.to_bits()]),
                Filter::DirectionalBlur { angle, blur } => out.extend_from_slice(&[angle.to_bits(), blur.to_bits()]),
            }
        }
        out[start + 2] = (out.len() - start) as u32;
        for s in stages.as_slice() {
            let mut rec = [0u32; STAGE];
            match *s {
                FilterStage::Blur { sigma } => {
                    rec[0] = NV_FILTER_STAGE_BLUR;
                    rec[1] = sigma.to_bits();
                }
                FilterStage::Matrix(m) => {
                    rec[0] = NV_FILTER_STAGE_MATRIX;
                    for (w, v) in rec[1..21].iter_mut().zip(m.0) {
                        *w = v.to_bits();
                    }
                }
                FilterStage::DropShadow { dx, dy, sigma, spread, color } => {
                    rec[0] = NV_FILTER_STAGE_DROP_SHADOW;
                    rec[1] = dx.to_bits();
                    rec[2] = dy.to_bits();
                    rec[3] = sigma.to_bits();
                    rec[4] = spread.to_bits();
                    rec[21] = color.0;
                }
                FilterStage::Morphology { erode, rx, ry } => {
                    rec[0] = NV_FILTER_STAGE_MORPHOLOGY;
                    rec[1] = f32::from(u8::from(erode)).to_bits();
                    rec[2] = rx.to_bits();
                    rec[3] = ry.to_bits();
                }
                FilterStage::DirectionalBlur { sigma, angle_deg } => {
                    rec[0] = NV_FILTER_STAGE_DIRECTIONAL_BLUR;
                    rec[1] = sigma.to_bits();
                    rec[2] = angle_deg.to_bits();
                }
            }
            out.extend_from_slice(&rec);
        }
    }
}

#[inline]
fn valid_sigma(v: f32) -> bool {
    v.is_finite() && (0.0..=MAX_FILTER_BLUR_SIGMA).contains(&v)
}

#[inline]
fn valid_morph_radius(v: f32) -> bool {
    v.is_finite() && (0.0..=MAX_FILTER_MORPHOLOGY_RADIUS).contains(&v)
}

/// Validates the function section, returning the word index where it ends.
fn functions_end(words: &[u32], count: usize) -> Option<usize> {
    let mut at = HEADER;
    for _ in 0..count {
        let kind = FilterKind::try_from_u32(*words.get(at)?)?;
        let n = param_words(kind);
        let params = words.get(at + 1..at + 1 + n)?;
        let floats = if kind == FilterKind::DropShadow { &params[..4] } else { params };
        if !floats.iter().all(|w| f32::from_bits(*w).is_finite()) {
            return None;
        }
        let ok = match kind {
            FilterKind::Blur => valid_sigma(f32::from_bits(params[0])),
            FilterKind::DirectionalBlur => valid_sigma(f32::from_bits(params[1])),
            FilterKind::DropShadow => {
                let spread = f32::from_bits(params[3]);
                valid_sigma(f32::from_bits(params[2]))
                    && (-MAX_FILTER_MORPHOLOGY_RADIUS..=MAX_FILTER_MORPHOLOGY_RADIUS).contains(&spread)
            }
            FilterKind::Dilate | FilterKind::Erode => {
                valid_morph_radius(f32::from_bits(params[0]))
                    && valid_morph_radius(f32::from_bits(params[1]))
            }
            _ => true,
        };
        if !ok {
            return None;
        }
        at += 1 + n;
    }
    Some(at)
}

fn stages_bounded(words: &[u32], offset: usize, stage_count: usize) -> bool {
    let Some(tail) = words.get(offset..) else { return false };
    tail.as_chunks::<STAGE>().0.iter().take(stage_count).all(|rec| match rec[0] {
        NV_FILTER_STAGE_BLUR | NV_FILTER_STAGE_DIRECTIONAL_BLUR => valid_sigma(f32::from_bits(rec[1])),
        NV_FILTER_STAGE_DROP_SHADOW => {
            let spread = f32::from_bits(rec[4]);
            valid_sigma(f32::from_bits(rec[3]))
                && (-MAX_FILTER_MORPHOLOGY_RADIUS..=MAX_FILTER_MORPHOLOGY_RADIUS).contains(&spread)
        }
        NV_FILTER_STAGE_MORPHOLOGY => {
            valid_morph_radius(f32::from_bits(rec[2])) && valid_morph_radius(f32::from_bits(rec[3]))
        }
        _ => true,
    })
}

impl FlatResource for FilterListRes {
    const KIND: Key64 = Key64::of(FILTER_LIST_RECORD.kind_name);
    type View<'a> = FilterListView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        Self::encode(&self.0, out);
        true
    }

    fn validate(words: &[u32]) -> bool {
        let [functions, stages, offset, ..] = *words else { return false };
        RULES.accept(words, words_as_le_bytes)
            && functions_end(words, functions as usize) == Some(offset as usize)
            && stages_bounded(words, offset as usize, stages as usize)
    }

    #[inline]
    fn view(words: ValidatedWords<'_, Self>) -> FilterListView<'_> {
        FilterListView(words.as_slice())
    }
}

/// Borrowed view over validated [`FilterListRes`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterListView<'a>(&'a [u32]);

impl<'a> FilterListView<'a> {
    /// A view over `words` when they are a valid payload.
    #[inline]
    pub fn new(words: &'a [u32]) -> Option<Self> {
        FilterListRes::validate(words).then_some(Self(words))
    }

    /// The raw payload words.
    #[inline]
    pub const fn words(self) -> &'a [u32] {
        self.0
    }

    /// Raw native material hint byte stored in header word 3 (`0` = none).
    #[inline]
    pub const fn material_hint(self) -> u8 {
        self.0[3] as u8
    }

    /// The typed functions (preserving [`Self::material_hint`]).
    #[must_use]
    pub fn functions(self) -> FilterList {
        let w = self.0;
        let f = |i: usize| f32::from_bits(w[i]);
        let mut list = FilterList::NONE.with_material_hint(self.material_hint());
        let mut at = HEADER;
        for _ in 0..w[0] {
            let Some(kind) = FilterKind::try_from_u32(w[at]) else { break };
            let v = f(at + 1);
            list.push(match kind {
                FilterKind::Blur => Filter::Blur(v),
                FilterKind::Brightness => Filter::Brightness(v),
                FilterKind::Contrast => Filter::Contrast(v),
                FilterKind::Grayscale => Filter::Grayscale(v),
                FilterKind::HueRotate => Filter::HueRotate(v),
                FilterKind::Invert => Filter::Invert(v),
                FilterKind::Opacity => Filter::Opacity(v),
                FilterKind::Saturate => Filter::Saturate(v),
                FilterKind::Sepia => Filter::Sepia(v),
                FilterKind::DropShadow => {
                    Filter::DropShadow { x: v, y: f(at + 2), blur: f(at + 3), spread: f(at + 4), color: Rgba(w[at + 5]) }
                }
                FilterKind::Dilate => Filter::Dilate { x: v, y: f(at + 2) },
                FilterKind::Erode => Filter::Erode { x: v, y: f(at + 2) },
                FilterKind::DirectionalBlur => Filter::DirectionalBlur { angle: v, blur: f(at + 2) },
                FilterKind::Matrix => {
                    let mut m = [0.0; 20];
                    for (k, o) in m.iter_mut().enumerate() {
                        *o = f(at + 1 + k);
                    }
                    Filter::Matrix(ColorMatrix(m))
                }
            });
            at += 1 + param_words(kind);
        }
        list
    }

    /// The lowered stages.
    #[must_use]
    pub fn stages(self) -> FilterStages {
        let w = self.0;
        let mut out = FilterStages::EMPTY;
        for rec in w[w[2] as usize..].as_chunks::<STAGE>().0.iter().take(w[1] as usize) {
            let f = |i: usize| f32::from_bits(rec[i]);
            out.push(match rec[0] {
                NV_FILTER_STAGE_BLUR => FilterStage::Blur { sigma: f(1) },
                NV_FILTER_STAGE_MATRIX => {
                    let mut m = [0.0; 20];
                    for (k, o) in m.iter_mut().enumerate() {
                        *o = f(1 + k);
                    }
                    FilterStage::Matrix(ColorMatrix(m))
                }
                NV_FILTER_STAGE_MORPHOLOGY => FilterStage::Morphology { erode: f(1) != 0.0, rx: f(2), ry: f(3) },
                NV_FILTER_STAGE_DIRECTIONAL_BLUR => FilterStage::DirectionalBlur { sigma: f(1), angle_deg: f(2) },
                _ => FilterStage::DropShadow { dx: f(1), dy: f(2), sigma: f(3), spread: f(4), color: Rgba(rec[21]) },
            });
        }
        out
    }
}
