//! Direct-FFI frame forwarding, CPU fallback lease construction, and declarative `Node` helpers
//! for [`super::GpuSurface`].

use nativeview_abi::external_frame::{NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES};
use nativeview_abi::NvModStatus;
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FrameColorRange, FrameColorSpace, FramePixelFormat,
    FrameSourceId, FrameTransfer,
};

#[cfg(feature = "view")]
use nativeview_store::NodeId;
#[cfg(feature = "view")]
use nativeview_style::TypedStyle;
#[cfg(feature = "view")]
use nativeview_view::{Modifier, MountCx, Node};

use crate::spec::{
    CpuFrameDescriptor, DirectGpuSurfaceClient, GpuFrameDescriptor, GpuSurfaceBackingKind,
    GpuSurfaceCapabilities, GpuSurfacePixelFormat,
};

#[cfg(feature = "view")]
use super::{GpuSurfaceId, GpuSurfaceValue};

#[inline]
fn backing_kind_from_abi(raw: u8) -> Option<GpuSurfaceBackingKind> {
    GpuSurfaceBackingKind::try_from_u8(raw)
}

#[inline]
fn pixel_format_from_abi(raw: u8) -> Option<GpuSurfacePixelFormat> {
    GpuSurfacePixelFormat::try_from_u8(raw)
}

#[inline]
fn caps_support_backing(caps: GpuSurfaceCapabilities, kind: GpuSurfaceBackingKind) -> bool {
    if !caps.supported {
        return false;
    }
    match kind {
        GpuSurfaceBackingKind::CpuBuffer => caps.supports_cpu_fallback,
        GpuSurfaceBackingKind::Iosurface => caps.supports_iosurface,
        GpuSurfaceBackingKind::D3d11SharedHandle => caps.supports_d3d11_shared_handle,
        GpuSurfaceBackingKind::DmaBuf => caps.supports_dmabuf,
        GpuSurfaceBackingKind::AndroidHardwareBuffer => caps.supports_ahardware_buffer,
    }
}

pub(super) fn forward_lease_to_client(
    client: &DirectGpuSurfaceClient,
    caps: Option<GpuSurfaceCapabilities>,
    surface_id: u32,
    lease: &ExternalFrameLease,
) {
    let frame = lease.frame();
    let Some(pixel_format) = pixel_format_from_abi(frame.pixel_format) else {
        return;
    };
    let backing_kind = backing_kind_from_abi(frame.backing_kind);

    if frame.is_gpu_backed()
        && let Some(backing_kind) = backing_kind
        && backing_kind != GpuSurfaceBackingKind::CpuBuffer
    {
        let try_gpu = caps.is_none_or(|c| caps_support_backing(c, backing_kind));
        if try_gpu {
            let desc = GpuFrameDescriptor {
                surface_id,
                width: frame.width,
                height: frame.height,
                stride_bytes: frame.planes[0].stride_bytes,
                backing_kind,
                pixel_format,
                flags: u16::from(frame.flags),
                reserved: 0,
                frame_seq: frame.frame_seq,
                raw_handle: frame.raw_handle,
                aux_handle: frame.aux_handle,
            };
            match client.publish_gpu_frame(desc) {
                Ok(()) => return,
                Err(NvModStatus::Unsupported) => {
                    // Fall through to CPU upload fallback below.
                }
                Err(_) => return,
            }
        }
    }

    if caps.is_some_and(|c| !c.supported || !c.supports_cpu_fallback) {
        return;
    }
    let Some(mapped) = lease.map_cpu() else {
        return;
    };
    let (Some(pixels), Some(stride_bytes)) = (mapped.plane(0), mapped.plane_stride(0)) else {
        return;
    };
    let cpu_desc = CpuFrameDescriptor {
        surface_id,
        width: frame.width,
        height: frame.height,
        stride_bytes,
        pixel_format,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
        frame_seq: frame.frame_seq,
    };
    let _ = client.publish_cpu_frame(cpu_desc, pixels);
}

/// [`Modifier`] attaching a [`super::GpuSurface`] row `(surface_id, frame_rev)` directly to a
/// [`Node`], backed by the macro-generated [`GpuSurfaceValue`] row struct.
#[cfg(feature = "view")]
pub type GpuSurfaceModifier = GpuSurfaceValue;

#[cfg(feature = "view")]
impl Modifier for GpuSurfaceValue {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        self.write(&mut cx.tx, node);
    }
}

/// Builds a full-bleed NativeView [`Node`] bound directly to GPU external surface `surface_id`.
#[cfg(feature = "view")]
#[must_use]
pub fn gpu_surface_view(surface_id: u32, frame_rev: u32, test_id: &'static str) -> Node {
    Node::new()
        .test_id(test_id)
        .with(GpuSurfaceModifier {
            surface_id: GpuSurfaceId(surface_id),
            frame_rev,
        })
        .style(|| TypedStyle::new().width_pct(100.0).height_pct(100.0))
}

/// Constructs a safe CPU-backed [`ExternalFrameLease`] from tight straight-alpha RGBA8888 bytes
/// (used as a fallback when no zero-copy GPU external texture backing is available).
pub fn cpu_rgba_lease(
    surface_id: u32,
    width: u32,
    height: u32,
    frame_seq: u64,
    rgba: Vec<u8>,
) -> Result<ExternalFrameLease, String> {
    let stride_bytes = width
        .checked_mul(4)
        .ok_or_else(|| "cpu_rgba_lease width * 4 overflow".to_owned())?;
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes,
        pixel_stride: 4,
        _pad: 0,
    };
    let desc = CpuFrameDesc {
        width,
        height,
        pixel_format: FramePixelFormat::Rgba8,
        color_space: FrameColorSpace::Srgb,
        transfer: FrameTransfer::Srgb,
        color_range: FrameColorRange::Full,
        rotation_deg: 0,
        mirrored: false,
        source_id: FrameSourceId(surface_id),
        timestamp_ns: frame_seq.saturating_mul(16_666_667),
        frame_seq,
        planes,
    };
    ExternalFrameLease::from_cpu_buffer(desc, rgba.into_boxed_slice())
        .map_err(|e| format!("ExternalFrameLease::from_cpu_buffer failed: {e:?}"))
}
