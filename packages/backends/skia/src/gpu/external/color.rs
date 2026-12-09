//! Color-space mapping and GPU render-target blit helpers for external textures.

use nativeview_resources::external_frame::{ExternalFrame, FrameColorSpace, FrameTransfer};
use skia_safe::gpu::{self, DirectContext};
use skia_safe::{named_primaries, named_transfer_fn, ColorSpace, Image, ImageInfo};

/// Maps `frame`'s color primaries and transfer characteristics to a Skia CICP [`ColorSpace`].
#[inline]
pub(crate) fn resolve_frame_color_space(frame: &ExternalFrame) -> Option<ColorSpace> {
    let primaries = match frame.color_space_enum().unwrap_or(FrameColorSpace::Rec709) {
        FrameColorSpace::Bt2020 => named_primaries::CicpId::Rec2020,
        FrameColorSpace::DisplayP3 => named_primaries::CicpId::SMPTE_EG_432_1,
        FrameColorSpace::Rec601 => named_primaries::CicpId::Rec601,
        FrameColorSpace::Rec709 | FrameColorSpace::Srgb | FrameColorSpace::Unspecified => {
            named_primaries::CicpId::Rec709
        }
    };
    let transfer = match frame.transfer_enum().unwrap_or(FrameTransfer::Unspecified) {
        FrameTransfer::Pq => named_transfer_fn::CicpId::PQ,
        FrameTransfer::Hlg => named_transfer_fn::CicpId::HLG,
        FrameTransfer::Linear => named_transfer_fn::CicpId::Linear,
        FrameTransfer::Srgb => named_transfer_fn::CicpId::SRGB,
        FrameTransfer::Unspecified => match frame.color_space_enum() {
            Some(FrameColorSpace::Bt2020) => named_transfer_fn::CicpId::Rec2020_10bit,
            Some(FrameColorSpace::DisplayP3) => named_transfer_fn::CicpId::SRGB,
            _ => return None,
        },
    };
    ColorSpace::new_cicp(primaries, transfer)
}

pub(super) fn blit_gpu_texture_to_rt(
    dc: &mut DirectContext, image: &Image, dst_cs: Option<ColorSpace>, mipmapped: bool,
) -> Option<Image> {
    let info = ImageInfo::new_n32_premul((image.width(), image.height()), dst_cs);
    let mut surface = gpu::surfaces::render_target(
        dc, gpu::Budgeted::Yes, &info, None, gpu::SurfaceOrigin::TopLeft, None, Some(mipmapped), None,
    )?;
    surface.canvas().draw_image(image, (0, 0), None);
    Some(surface.image_snapshot())
}
