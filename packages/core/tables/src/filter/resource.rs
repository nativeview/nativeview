//! [`FilterListRes`] (`nv.res.filter_list`): the typed functions of a filter list followed by its
//! lowered stages, so the Web emits CSS from the functions and every other host reads the stages.
//!
//! Words: `[function count, stage count, stage offset]`, functions (tag + params: `1` value for
//! `blur`..`sepia`, `x, y, blur, rgba` for `drop-shadow`, `20` values for a matrix), then stage
//! records of `NV_FILTER_STAGE_WORDS` words (`[kind, f0..f19, rgba]`).

use nativeview_abi::{
    Key64, NV_FILTER_HEADER_WORDS, NV_FILTER_STAGE_BLUR, NV_FILTER_STAGE_DROP_SHADOW, NV_FILTER_STAGE_MATRIX,
    NV_FILTER_STAGE_WORDS,
};
use nativeview_store::{FlatResource, Rgba, ValidatedWords};

use super::{ColorMatrix, Filter, FilterKind, FilterList, FilterStage, FilterStages};

const HEADER: usize = NV_FILTER_HEADER_WORDS as usize;
const STAGE: usize = NV_FILTER_STAGE_WORDS as usize;

/// A filter list as a flat resource (`Visual::filter`, `Visual::backdrop_filter`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FilterListRes(pub FilterList);

/// Parameter words following a function's tag.
const fn param_words(kind: FilterKind) -> usize {
    match kind {
        FilterKind::DropShadow => 4,
        FilterKind::Matrix => 20,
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
        out.extend_from_slice(&[list.len() as u32, stages.len() as u32, 0]);
        for f in list.as_slice() {
            out.push(f.kind() as u32);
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
                Filter::DropShadow { x, y, blur, color } => {
                    out.extend_from_slice(&[x.to_bits(), y.to_bits(), blur.to_bits(), color.0]);
                }
                Filter::Matrix(m) => out.extend(m.0.iter().map(|v| v.to_bits())),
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
                FilterStage::DropShadow { dx, dy, sigma, color } => {
                    rec[0] = NV_FILTER_STAGE_DROP_SHADOW;
                    rec[1] = dx.to_bits();
                    rec[2] = dy.to_bits();
                    rec[3] = sigma.to_bits();
                    rec[21] = color.0;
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
        let kind = FilterKind::from_tag(*words.get(at)?)?;
        let n = param_words(kind);
        let params = words.get(at + 1..at + 1 + n)?;
        let floats = if kind == FilterKind::DropShadow { &params[..3] } else { params };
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
        let [count, stages, offset, ..] = *words else { return false };
        let (count, stages, offset) = (count as usize, stages as usize, offset as usize);
        if count > FilterList::CAPACITY || stages > FilterList::CAPACITY {
            return false;
        }
        if functions_end(words, count) != Some(offset) || words.len() != offset + stages * STAGE {
            return false;
        }
        words[offset..].chunks_exact(STAGE).all(|rec| {
            let finite = |r: core::ops::Range<usize>| rec[r].iter().all(|w| f32::from_bits(*w).is_finite());
            match rec[0] {
                NV_FILTER_STAGE_BLUR => finite(1..2),
                NV_FILTER_STAGE_MATRIX => finite(1..21),
                NV_FILTER_STAGE_DROP_SHADOW => finite(1..4),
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

    /// The typed functions.
    #[must_use]
    pub fn functions(self) -> FilterList {
        let w = self.0;
        let f = |i: usize| f32::from_bits(w[i]);
        let mut list = FilterList::NONE;
        let mut at = HEADER;
        for _ in 0..w[0] {
            let Some(kind) = FilterKind::from_tag(w[at]) else { break };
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
                FilterKind::DropShadow => Filter::DropShadow { x: v, y: f(at + 2), blur: f(at + 3), color: Rgba(w[at + 4]) },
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
        for rec in w[w[2] as usize..].chunks_exact(STAGE).take(w[1] as usize) {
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
                _ => FilterStage::DropShadow { dx: f(1), dy: f(2), sigma: f(3), color: Rgba(rec[21]) },
            });
        }
        out
    }
}
