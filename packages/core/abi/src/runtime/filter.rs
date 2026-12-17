//! Layout constants of the lowered filter stage chain in `nv.res.filter_list` resources
//! (`Visual::filter` / `Visual::backdrop_filter`), shared by every host's stage reader.
//!
//! Payload words: `[function count, stage count, stage word offset]`, the typed functions (read
//! only by Rust), then `stage count` records of [`NV_FILTER_STAGE_WORDS`] words each:
//! `[kind, f0..f19, rgba]`.
//!
//! - [`NV_FILTER_STAGE_BLUR`]: `f0` = Gaussian standard deviation in logical pixels.
//! - [`NV_FILTER_STAGE_MATRIX`]: `f0..f19` = row-major 4×5 color matrix on unpremultiplied sRGB
//!   with the bias column in `0..=1` units; the output is clamped to `0..=1`.
//! - [`NV_FILTER_STAGE_DROP_SHADOW`]: `f0`, `f1` = offset, `f2` = standard deviation, `f3` =
//!   spread (silhouette dilate `> 0` / erode `< 0` before the blur), `rgba` = straight
//!   `r | g << 8 | b << 16 | a << 24` shadow color.
//! - [`NV_FILTER_STAGE_MORPHOLOGY`]: `f0` = `0` dilate / `1` erode, `f1`, `f2` = x / y radius.
//! - [`NV_FILTER_STAGE_DIRECTIONAL_BLUR`]: `f0` = standard deviation along the direction, `f1` =
//!   angle in degrees (`0` = horizontal, `90` = vertical).

use nativeview_abi_macros::abi_consts;

abi_consts! {
    pub(super) const FILTER_CONSTS;

    /// Header words of an `nv.res.filter_list` payload (function count, stage count, stage offset).
    pub const NV_FILTER_HEADER_WORDS: u32 = 3;
    /// Words per lowered filter stage record (`[kind, f0..f19, rgba]`).
    pub const NV_FILTER_STAGE_WORDS: u32 = 22;
    /// Maximum filter functions in one list, and so stages in one chain.
    pub const NV_FILTER_MAX_STAGES: u32 = 8;
    /// Stage kind: Gaussian blur (`f0` = standard deviation).
    pub const NV_FILTER_STAGE_BLUR: u32 = 1;
    /// Stage kind: 4×5 color matrix (`f0..f19`, row-major, bias in `0..=1`).
    pub const NV_FILTER_STAGE_MATRIX: u32 = 2;
    /// Stage kind: drop shadow (`f0` dx, `f1` dy, `f2` standard deviation, `f3` spread, `rgba` color).
    pub const NV_FILTER_STAGE_DROP_SHADOW: u32 = 3;
    /// Stage kind: morphology (`f0` 0 dilate / 1 erode, `f1` x radius, `f2` y radius).
    pub const NV_FILTER_STAGE_MORPHOLOGY: u32 = 4;
    /// Stage kind: directional blur (`f0` standard deviation, `f1` angle in degrees).
    pub const NV_FILTER_STAGE_DIRECTIONAL_BLUR: u32 = 5;
}
