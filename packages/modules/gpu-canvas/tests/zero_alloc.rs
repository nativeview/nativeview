use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::external_frame::{
    NvFramePlane, NvVideoFrame, NV_FRAME_FLAG_GPU_BACKED, NV_VIDEO_FRAME_MAX_PLANES,
    NV_VIDEO_FRAME_VERSION,
};
use nativeview_abi::{NvModStatus, SurfaceId, SurfaceToken};
use nativeview_gpu_canvas::{
    box_gpu_surface_host_ops, CpuFrameDescriptor, DirectGpuSurfaceClient, GpuFrameDescriptor,
    GpuSurfaceBackend, GpuSurfaceBackingKind, GpuSurfaceCapabilities, GpuSurfaceFrameHub,
    GpuSurfacePixelFormat,
};
use nativeview_resources::external_frame::{
    ExternalFrameLease, FrameBackingKind, FrameColorRange, FrameColorSpace, FramePixelFormat,
    FrameTransfer,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

struct CountingGpuHost {
    caps: GpuSurfaceCapabilities,
    gpu_publishes: AtomicU64,
    removals: AtomicU64,
}

impl GpuSurfaceBackend for CountingGpuHost {
    fn capabilities(&self, _surface: SurfaceToken) -> Result<GpuSurfaceCapabilities, NvModStatus> {
        Ok(self.caps)
    }

    fn publish_gpu_frame(
        &self,
        _surface: SurfaceToken,
        _frame: GpuFrameDescriptor,
    ) -> Result<(), NvModStatus> {
        self.gpu_publishes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn publish_cpu_frame(
        &self,
        _surface: SurfaceToken,
        _frame: CpuFrameDescriptor,
        _pixels: &[u8],
    ) -> Result<(), NvModStatus> {
        Ok(())
    }

    fn remove_surface(&self, _surface: SurfaceToken, _surface_id: u32) -> Result<(), NvModStatus> {
        self.removals.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

static STATIC_REFS: AtomicUsize = AtomicUsize::new(1);

unsafe extern "C" fn static_retain(_ctx: *mut c_void) {
    STATIC_REFS.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn static_release(_ctx: *mut c_void) {
    STATIC_REFS.fetch_sub(1, Ordering::Relaxed);
}

fn static_gpu_lease(surface_id: u32, frame_seq: u64) -> ExternalFrameLease {
    STATIC_REFS.fetch_add(1, Ordering::Relaxed);
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: 64 * 4,
        pixel_stride: 4,
        _pad: 0,
    };
    let frame = NvVideoFrame {
        version: NV_VIDEO_FRAME_VERSION,
        plane_count: 1,
        pixel_format: FramePixelFormat::Bgra8 as u8,
        color_space: FrameColorSpace::Srgb as u8,
        transfer: FrameTransfer::Srgb as u8,
        color_range: FrameColorRange::Full as u8,
        flags: NV_FRAME_FLAG_GPU_BACKED,
        _pad0: 0,
        width: 64,
        height: 64,
        rotation_deg: 0,
        _pad1: 0,
        source_id: surface_id,
        timestamp_ns: frame_seq * 16_666_667,
        frame_seq,
        planes,
        backing_kind: FrameBackingKind::Iosurface as u8,
        _pad2: [0; 3],
        raw_handle: 0xDEAD_BEEF,
        aux_handle: 77,
        lease_ctx: core::ptr::null_mut(),
        retain_fn: Some(static_retain),
        release_fn: Some(static_release),
        map_cpu_fn: None,
        unmap_cpu_fn: None,
        _reserved_ptr: core::ptr::null_mut(),
    };
    // SAFETY: `STATIC_REFS` tracks retain/release symmetrically across the test lifetime.
    unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid static GPU lease")
}

#[test]
fn gpu_surface_direct_publish_gpu_frame_is_zero_alloc_with_positive_control() {
    assert_counts_only_this_thread();
    let (len, ctrl_allocs) = count_allocs(|| std::hint::black_box(vec![1u8; 32]).len());
    assert_eq!(len, 32);
    assert!(ctrl_allocs > 0, "positive control must record heap allocation");

    let host = Arc::new(CountingGpuHost {
        caps: GpuSurfaceCapabilities {
            supported: true,
            supports_iosurface: true,
            supports_d3d11_shared_handle: false,
            supports_dmabuf: false,
            supports_ahardware_buffer: false,
            supports_cpu_fallback: true,
            preferred_backing: GpuSurfaceBackingKind::Iosurface,
            reserved0: 0,
        },
        gpu_publishes: AtomicU64::new(0),
        removals: AtomicU64::new(0),
    });
    let owned = box_gpu_surface_host_ops(Arc::clone(&host));
    let surf = SurfaceToken::new(SurfaceId::ROOT, 1);
    let direct = DirectGpuSurfaceClient::from_owned_ops(&owned, surf).expect("direct client");

    let (caps, caps_allocs) = count_allocs(|| direct.capabilities().expect("caps"));
    assert!(caps.supported && caps.supports_iosurface);
    assert_eq!(caps_allocs, 0, "capabilities must be 0-alloc");

    let desc = GpuFrameDescriptor {
        surface_id: 5,
        width: 1280,
        height: 720,
        stride_bytes: 1280 * 4,
        backing_kind: GpuSurfaceBackingKind::Iosurface,
        pixel_format: GpuSurfacePixelFormat::Bgra8,
        flags: 0,
        reserved: 0,
        frame_seq: 1,
        raw_handle: 0x1000,
        aux_handle: 9,
    };
    let (_, direct_pub_allocs) = count_allocs(|| {
        for seq in 1..=16u64 {
            let mut d = desc;
            d.frame_seq = seq;
            direct.publish_gpu_frame(d).expect("publish_gpu_frame");
        }
    });
    assert_eq!(
        direct_pub_allocs, 0,
        "DirectGpuSurfaceClient::publish_gpu_frame must be 0-alloc"
    );

    // Warm GpuSurfaceFrameHub dual-publish path must also be 0-alloc for GPU leases.
    let hub_client = DirectGpuSurfaceClient::from_owned_ops(&owned, surf).expect("hub client");
    let hub = GpuSurfaceFrameHub::with_direct_client(hub_client);
    // Warm up the slot once before measuring steady-state publish_surface.
    assert!(hub.publish_surface(5, static_gpu_lease(5, 1)));
    let warm_lease = static_gpu_lease(5, 2);
    let (ok, hub_pub_allocs) = count_allocs(|| hub.publish_surface(5, warm_lease));
    assert!(ok);
    assert_eq!(
        hub_pub_allocs, 0,
        "warm GpuSurfaceFrameHub::publish_surface(GPU lease) must be 0-alloc"
    );

    let (_, rm_allocs) = count_allocs(|| direct.remove_surface(5).expect("remove_surface"));
    assert_eq!(rm_allocs, 0, "remove_surface must be 0-alloc");
    assert_eq!(host.gpu_publishes.load(Ordering::Relaxed), 18);
    assert_eq!(host.removals.load(Ordering::Relaxed), 1);
}
