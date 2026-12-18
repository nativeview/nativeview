//! [`FilterListRes`] (`nv.res.filter_list`): the typed functions of a filter list followed by its
//! lowered stages, so the Web emits CSS from the functions and every other host reads the stages.
//!
//! Words: `[function count, stage count, stage offset]`, functions (tag + params: `1` value for
//! `blur`..`sepia`, `x, y, blur, spread, rgba` for `drop-shadow`, `20` values for a matrix, `x, y`
//! for dilate / erode, `angle, blur` for a directional blur), then stage records of
//! `NV_FILTER_STAGE_WORDS` words (`[kind, f0..f19, rgba]`).

use nativeview_abi::{
    Key64, NV_FILTER_HEADER_WORDS, NV_FILTER_STAGE_BLUR, NV_FILTER_STAGE_DIRECTIONAL_BLUR, NV_FILTER_STAGE_DROP_SHADOW,
    NV_FILTER_STAGE_MATRIX, NV_FILTER_STAGE_MORPHOLOGY, NV_FILTER_STAGE_WORDS,
};
use nativeview_store::{FlatResource, Rgba, ValidatedWords};

use super::{BlurMaterial, ColorMatrix, Filter, FilterKind, FilterList, FilterStage, FilterStages};

const HEADER: usize = NV_FILTER_HEADER_WORDS as usize;
const STAGE: usize = NV_FILTER_STAGE_WORDS as usize;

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
            BlurMaterial::to_hint_word(list.material_hint()),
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
        at += 1 + n;
    }
    Some(at)
}

impl FlatResource for FilterListRes {
    const KIND: Key64 = Key64::of("nv.res.filter_list");
    type View<'a> = FilterListView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        Self::encode(&self.0, out);
        true
    }

    fn validate(words: &[u32]) -> bool {
        let [count, stages, offset, hint, ..] = *words else { return false };
        if !BlurMaterial::is_valid_hint_word(hint) {
            return false;
        }
        let (count, stages, offset) = (count as usize, stages as usize, offset as usize);
        if count > FilterList::CAPACITY || stages > FilterList::CAPACITY {
            return false;
        }
        if functions_end(words, count) != Some(offset) || words.len() != offset + stages * STAGE {
            return false;
        }
        words[offset..].as_chunks::<STAGE>().0.iter().all(|rec| {
            let finite = |r: core::ops::Range<usize>| rec[r].iter().all(|w| f32::from_bits(*w).is_finite());
            match rec[0] {
                NV_FILTER_STAGE_BLUR => finite(1..2),
                NV_FILTER_STAGE_MATRIX => finite(1..21),
                NV_FILTER_STAGE_DROP_SHADOW => finite(1..5),
                NV_FILTER_STAGE_MORPHOLOGY | NV_FILTER_STAGE_DIRECTIONAL_BLUR => finite(1..4),
                _ => false,
            }
        })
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

    /// Optional native [`BlurMaterial`] hint stored in header word 3.
    #[inline]
    pub const fn material_hint(self) -> Option<BlurMaterial> {
        match BlurMaterial::from_hint_word(self.0[3]) {
            Ok(hint) => hint,
            Err(()) => None,
        }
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
