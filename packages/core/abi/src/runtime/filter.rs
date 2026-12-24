//! Stage kinds and material hints of `nv.res.filter_list` (`Visual::filter` /
//! `Visual::backdrop_filter`) for every host. The payload's layout, its rules and the meaning of
//! each stage's parameters are `nativeview_tables::filter::FILTER_LIST_RECORD`, from which each
//! host's reader is generated.

use nativeview_abi_macros::abi_consts;

abi_consts! {
    pub(super) const FILTER_CONSTS;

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
    /// `nv.res.filter_list` header word 3: no native backdrop blur material hint.
    pub const NV_BLUR_MATERIAL_NONE: u32 = 0;
    /// `nv.res.filter_list` header word 3: `BlurMaterial::UltraThin` native material hint.
    pub const NV_BLUR_MATERIAL_ULTRA_THIN: u32 = 1;
    /// `nv.res.filter_list` header word 3: `BlurMaterial::Thin` native material hint.
    pub const NV_BLUR_MATERIAL_THIN: u32 = 2;
    /// `nv.res.filter_list` header word 3: `BlurMaterial::Regular` native material hint.
    pub const NV_BLUR_MATERIAL_REGULAR: u32 = 3;
    /// `nv.res.filter_list` header word 3: `BlurMaterial::Thick` native material hint.
    pub const NV_BLUR_MATERIAL_THICK: u32 = 4;
    /// `nv.res.filter_list` header word 3: `BlurMaterial::Chrome` native material hint.
    pub const NV_BLUR_MATERIAL_CHROME: u32 = 5;
    /// `nv.res.filter_list` header word 3: `BlurMaterial::SystemMaterial` native material hint.
    pub const NV_BLUR_MATERIAL_SYSTEM_MATERIAL: u32 = 6;
    /// Largest valid `NV_BLUR_MATERIAL_*` header hint value.
    pub const NV_BLUR_MATERIAL_MAX: u32 = 6;
}
