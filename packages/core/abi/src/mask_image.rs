//! Tags and modes of `nv.res.mask_image` (`Visual::mask_image`) for every host. The record's layout
//! and rules are `nativeview_tables::tables::MASK_IMAGE_RECORD`, from which each host's reader is
//! generated.

use nativeview_abi_macros::abi_consts;

abi_consts! {
    pub(crate) const MASK_IMAGE_CONSTS;

    /// `nv.res.mask_image` header tag: linear gradient mask.
    pub const NV_MASK_IMAGE_TAG_LINEAR: u32 = 1;
    /// `nv.res.mask_image` header tag: radial gradient mask.
    pub const NV_MASK_IMAGE_TAG_RADIAL: u32 = 2;
    /// `nv.res.mask_image` header tag: conic (angular sweep) gradient mask.
    pub const NV_MASK_IMAGE_TAG_CONIC: u32 = 3;
    /// `nv.res.mask_image` header tag: external/asset image URI mask.
    pub const NV_MASK_IMAGE_TAG_IMAGE: u32 = 4;
    /// `nv.res.mask_image` header tag: subtractive shape cutout mask (`1..=64` `nv.res.box_shape` holes).
    pub const NV_MASK_IMAGE_TAG_CUTOUT: u32 = 5;

    /// `nv.res.mask_image` `Cutout` flag: also clip paint and hit-testing to the node's border box.
    pub const NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX: u32 = 1 << 0;
    /// Maximum number of cutout shapes carried in one `NV_MASK_IMAGE_TAG_CUTOUT` mask record.
    pub const NV_MASK_CUTOUT_MAX_SHAPES: u32 = 64;

    /// `nv.res.mask_image` mask mode: alpha channel masks target (`mask-mode: alpha`, default).
    pub const NV_MASK_MODE_ALPHA: u32 = 0;
    /// `nv.res.mask_image` mask mode: Rec. 709 luminance × alpha masks target (`mask-mode: luminance`).
    pub const NV_MASK_MODE_LUMINANCE: u32 = 1;
}
