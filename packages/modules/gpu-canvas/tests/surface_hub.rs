use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Serializes tests that register or observe the process-wide `DirectHostRegistry::global()`.
static GLOBAL_REGISTRY_LOCK: Mutex<()> = Mutex::new(());

use nativeview_abi::external_frame::{
    NvFramePlane, NvMappedPlane, NvVideoFrame, NV_FRAME_FLAG_CPU_MAPPABLE,
    NV_FRAME_FLAG_GPU_BACKED, NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_VERSION,
};
use nativeview_abi::{NvModStatus, SurfaceId, SurfaceToken};
use nativeview_gpu_canvas::{
    box_gpu_surface_host_ops, cpu_rgba_lease, gpu_surface_texture_id, CpuFrameDescriptor,
    DirectGpuSurfaceClient, GpuFrameDescriptor, GpuSurfaceBackend, GpuSurfaceBackingKind,
    GpuSurfaceCapabilities, GpuSurfaceFrameHub, GpuSurfacePixelFormat,
};
use nativeview_resources::external_frame::{
    ExternalFrameLease, ExternalTextureId, FrameBackingKind, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer,
};

struct MockHostState {
    caps: GpuSurfaceCapabilities,
    gpu_status: NvModStatus,
    gpu_frames: Mutex<Vec<GpuFrameDescriptor>>,
    cpu_frames: Mutex<Vec<(CpuFrameDescriptor, Vec<u8>)>>,
    removed: Mutex<Vec<u32>>,
    gpu_calls: AtomicUsize,
}

impl MockHostState {
    fn new(caps: GpuSurfaceCapabilities, gpu_status: NvModStatus) -> Arc<Self> {
        Arc::new(Self {
            caps,
            gpu_status,
            gpu_frames: Mutex::new(Vec::new()),
            cpu_frames: Mutex::new(Vec::new()),
            removed: Mutex::new(Vec::new()),
            gpu_calls: AtomicUsize::new(0),
        })
    }
}

impl GpuSurfaceBackend for MockHostState {
    fn capabilities(&self, _surface: SurfaceToken) -> Result<GpuSurfaceCapabilities, NvModStatus> {
        Ok(self.caps)
    }

    fn publish_gpu_frame(
        &self,
        _surface: SurfaceToken,
        frame: GpuFrameDescriptor,
    ) -> Result<(), NvModStatus> {
        self.gpu_calls.fetch_add(1, Ordering::Relaxed);
        if self.gpu_status != NvModStatus::Ok {
            return Err(self.gpu_status);
        }
        if let Ok(mut guard) = self.gpu_frames.lock() {
            guard.push(frame);
        }
        Ok(())
    }

    fn publish_cpu_frame(
        &self,
        _surface: SurfaceToken,
        frame: CpuFrameDescriptor,
        pixels: &[u8],
    ) -> Result<(), NvModStatus> {
        if let Ok(mut guard) = self.cpu_frames.lock() {
            guard.push((frame, pixels.to_vec()));
        }
        Ok(())
    }

    fn remove_surface(&self, _surface: SurfaceToken, surface_id: u32) -> Result<(), NvModStatus> {
        if let Ok(mut guard) = self.removed.lock() {
            guard.push(surface_id);
        }
        Ok(())
    }
}

struct FakeGpuBacking {
    refs: AtomicUsize,
    bytes: Box<[u8]>,
    stride_bytes: u32,
}

unsafe extern "C" fn fake_gpu_retain(ctx: *mut c_void) {
    // SAFETY: `ctx` is a live `Box::into_raw(Box<FakeGpuBacking>)`.
    let b = unsafe { &*(ctx as *const FakeGpuBacking) };
    b.refs.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn fake_gpu_release(ctx: *mut c_void) {
    // SAFETY: `ctx` is a live `Box::into_raw(Box<FakeGpuBacking>)`.
    let b = unsafe { &*(ctx as *const FakeGpuBacking) };
    if b.refs.fetch_sub(1, Ordering::AcqRel) == 1 {
        // SAFETY: last reference dropped; reclaim once.
        drop(unsafe { Box::from_raw(ctx as *mut FakeGpuBacking) });
    }
}

unsafe extern "C" fn fake_gpu_map(
    ctx: *mut c_void,
    out_planes: *mut NvMappedPlane,
    max_planes: u32,
    out_plane_count: *mut u32,
) -> bool {
    if ctx.is_null() || out_planes.is_null() || out_plane_count.is_null() || max_planes == 0 {
        return false;
    }
    // SAFETY: `ctx` is live for the duration of the calling lease.
    let b = unsafe { &*(ctx as *const FakeGpuBacking) };
    // SAFETY: caller provides capacity >= 1 and valid `out_plane_count`.
    unsafe {
        *out_planes = NvMappedPlane {
            data: b.bytes.as_ptr(),
            len: b.bytes.len(),
            stride_bytes: b.stride_bytes,
            pixel_stride: 4,
            _pad: 0,
        };
        *out_plane_count = 1;
    }
    true
}

unsafe extern "C" fn fake_gpu_unmap(_ctx: *mut c_void) {}

fn fake_gpu_lease(
    surface_id: u32,
    backing_kind: FrameBackingKind,
    raw_handle: u64,
    aux_handle: u64,
    frame_seq: u64,
) -> ExternalFrameLease {
    let width = 4u32;
    let height = 2u32;
    let stride_bytes = width * 4;
    let bytes = vec![0xABu8; (stride_bytes * height) as usize].into_boxed_slice();
    let ctx = Box::into_raw(Box::new(FakeGpuBacking {
        refs: AtomicUsize::new(1),
        bytes,
        stride_bytes,
    })) as *mut c_void;
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes,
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
        flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE,
        _pad0: 0,
        width,
        height,
        rotation_deg: 0,
        _pad1: 0,
        source_id: surface_id,
        timestamp_ns: frame_seq * 16_666_667,
        frame_seq,
        planes,
        backing_kind: backing_kind as u8,
        _pad2: [0; 3],
        raw_handle,
        aux_handle,
        lease_ctx: ctx,
        retain_fn: Some(fake_gpu_retain),
        release_fn: Some(fake_gpu_release),
        map_cpu_fn: Some(fake_gpu_map),
        unmap_cpu_fn: Some(fake_gpu_unmap),
        _reserved_ptr: core::ptr::null_mut(),
    };
    // SAFETY: transfers 1 live ref on `FakeGpuBacking` with symmetric thread-safe callbacks.
    unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid fake GPU lease")
}

#[test]
fn gpu_surface_frame_hub_publishes_acquires_and_removes_leases() {
    let hub = GpuSurfaceFrameHub::new();
    assert_eq!(gpu_surface_texture_id(0), ExternalTextureId::NONE);
    assert!(gpu_surface_texture_id(7).is_valid());
    assert!(hub.acquire_latest_surface(7).is_none());

    let rgba = vec![255u8; 4 * 2 * 4];
    let lease = cpu_rgba_lease(7, 4, 2, 1, rgba).expect("valid CPU RGBA lease");
    assert!(hub.publish_surface(7, lease));
    let acquired = hub.acquire_latest_surface(7).expect("published lease");
    assert_eq!(acquired.frame().width, 4);
    assert_eq!(acquired.frame().height, 2);
    assert_eq!(acquired.frame().frame_seq, 1);

    let zero_lease = cpu_rgba_lease(0, 2, 2, 1, vec![0u8; 16]).expect("valid lease");
    assert!(!hub.publish_surface(0, zero_lease));

    assert!(hub.remove_surface(7));
    assert!(hub.acquire_latest_surface(7).is_none());
    assert!(!hub.remove_surface(7));
}

#[test]
fn dual_publish_forwards_gpu_frames_cpu_fallback_and_remove_surface() {
    let surf = SurfaceToken::new(SurfaceId::new(1, 0), 1);

    // 1. Host supporting IOSurface receives zero-copy GPU frame AND local hub stays updated.
    let gpu_caps = GpuSurfaceCapabilities {
        supported: true,
        supports_iosurface: true,
        supports_d3d11_shared_handle: false,
        supports_dmabuf: false,
        supports_ahardware_buffer: false,
        supports_cpu_fallback: true,
        preferred_backing: GpuSurfaceBackingKind::Iosurface,
        reserved0: 0,
    };
    let host = MockHostState::new(gpu_caps, NvModStatus::Ok);
    let owned = box_gpu_surface_host_ops(Arc::clone(&host));
    let client = DirectGpuSurfaceClient::from_owned_ops(&owned, surf).expect("valid client");
    let hub = GpuSurfaceFrameHub::with_direct_client(client);
    assert_eq!(hub.host_capabilities(), Some(gpu_caps));

    let lease = fake_gpu_lease(11, FrameBackingKind::Iosurface, 0xCAFE_BABE, 42, 3);
    assert!(hub.publish_surface(11, lease));
    assert_eq!(
        hub.acquire_latest_surface(11)
            .expect("local lease")
            .frame()
            .frame_seq,
        3
    );
    {
        let frames = host.gpu_frames.lock().expect("lock");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].surface_id, 11);
        assert_eq!(frames[0].raw_handle, 0xCAFE_BABE);
        assert_eq!(frames[0].aux_handle, 42);
        assert_eq!(frames[0].backing_kind, GpuSurfaceBackingKind::Iosurface);
        assert_eq!(frames[0].pixel_format, GpuSurfacePixelFormat::Bgra8);
        assert_eq!(frames[0].frame_seq, 3);
    }
    assert!(host.cpu_frames.lock().expect("lock").is_empty());

    // 2. Same host receives DMA-BUF frame (unsupported in caps) -> gracefully falls back to CPU.
    let dmabuf_lease = fake_gpu_lease(11, FrameBackingKind::DmaBuf, 99, 0, 4);
    assert!(hub.publish_surface(11, dmabuf_lease));
    assert_eq!(host.gpu_calls.load(Ordering::Relaxed), 1);
    {
        let cpu = host.cpu_frames.lock().expect("lock");
        assert_eq!(cpu.len(), 1);
        assert_eq!(cpu[0].0.surface_id, 11);
        assert_eq!(cpu[0].0.pixel_format, GpuSurfacePixelFormat::Bgra8);
        assert_eq!(cpu[0].0.frame_seq, 4);
        assert_eq!(cpu[0].1.len(), 4 * 2 * 4);
    }

    // 3. `remove_surface` forwards to Direct-FFI host AND evicts local slot.
    assert!(hub.remove_surface(11));
    assert!(hub.acquire_latest_surface(11).is_none());
    assert_eq!(*host.removed.lock().expect("lock"), vec![11]);

    // 4. Host advertising GPU support but returning `Unsupported` at runtime falls back to CPU.
    let fallback_host = MockHostState::new(gpu_caps, NvModStatus::Unsupported);
    let owned2 = box_gpu_surface_host_ops(Arc::clone(&fallback_host));
    let client2 = DirectGpuSurfaceClient::from_owned_ops(&owned2, surf).expect("client2");
    let hub2 = GpuSurfaceFrameHub::with_direct_client(client2);
    let lease2 = fake_gpu_lease(12, FrameBackingKind::Iosurface, 0x1234, 7, 5);
    assert!(hub2.publish_surface(12, lease2));
    assert_eq!(fallback_host.gpu_calls.load(Ordering::Relaxed), 1);
    assert_eq!(fallback_host.cpu_frames.lock().expect("lock").len(), 1);
}

#[test]
fn dual_publish_auto_discovers_global_direct_host_registry() {
    let _global_guard = GLOBAL_REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let caps = GpuSurfaceCapabilities {
        supported: true,
        supports_iosurface: true,
        supports_d3d11_shared_handle: false,
        supports_dmabuf: false,
        supports_ahardware_buffer: false,
        supports_cpu_fallback: true,
        preferred_backing: GpuSurfaceBackingKind::Iosurface,
        reserved0: 0,
    };
    let host = MockHostState::new(caps, NvModStatus::Ok);
    let owned = box_gpu_surface_host_ops(Arc::clone(&host));
    assert_eq!(owned.register_global(), NvModStatus::Ok);

    let hub = GpuSurfaceFrameHub::new();
    let rgba = vec![0x44u8; 2 * 2 * 4];
    let lease = cpu_rgba_lease(21, 2, 2, 9, rgba).expect("valid CPU lease");
    assert!(hub.publish_surface(21, lease));
    assert!(hub.remove_surface(21));

    let cpu_for_21 = host
        .cpu_frames
        .lock()
        .expect("lock")
        .iter()
        .filter(|(desc, _)| desc.surface_id == 21)
        .count();
    let removed_for_21 = host
        .removed
        .lock()
        .expect("lock")
        .iter()
        .filter(|&&id| id == 21)
        .count();
    assert_eq!(cpu_for_21, 1);
    assert_eq!(removed_for_21, 1);
    owned.unregister_global();
}

#[test]
fn clear_forwards_remove_surface_and_cv_pixel_buffer_falls_back_to_cpu() {
    let surf = SurfaceToken::new(SurfaceId::new(1, 0), 1);
    let caps = GpuSurfaceCapabilities {
        supported: true,
        supports_iosurface: true,
        supports_d3d11_shared_handle: false,
        supports_dmabuf: false,
        supports_ahardware_buffer: false,
        supports_cpu_fallback: true,
        preferred_backing: GpuSurfaceBackingKind::Iosurface,
        reserved0: 0,
    };
    let host = MockHostState::new(caps, NvModStatus::Ok);
    let owned = box_gpu_surface_host_ops(Arc::clone(&host));
    let client = DirectGpuSurfaceClient::from_owned_ops(&owned, surf).expect("client");
    let hub = GpuSurfaceFrameHub::with_direct_client(client);

    let cv_lease = fake_gpu_lease(31, FrameBackingKind::CvPixelBuffer, 0x5555, 0, 1);
    assert!(hub.publish_surface(31, cv_lease));
    assert_eq!(host.gpu_calls.load(Ordering::Relaxed), 0);
    assert_eq!(host.cpu_frames.lock().expect("lock").len(), 1);

    let io_lease = fake_gpu_lease(32, FrameBackingKind::Iosurface, 0x6666, 9, 2);
    assert!(hub.publish_surface(32, io_lease));

    hub.clear();
    assert!(hub.acquire_latest_surface(31).is_none());
    assert!(hub.acquire_latest_surface(32).is_none());
    let mut removed = host.removed.lock().expect("lock").clone();
    removed.sort_unstable();
    assert_eq!(removed, vec![31, 32]);
}

#[test]
fn bind_direct_host_env_binds_forwards_and_clears_without_unsafe_at_call_site() {
    let _global_guard = GLOBAL_REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use core::mem::size_of;
    use nativeview_abi::{DirectHostRegistry, InterfaceId, NvDirectHostEnv, NV_DIRECT_ABI_VERSION};

    unsafe extern "C" fn resolve_from_reg(
        ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        struct_size: usize,
    ) -> *const c_void {
        // SAFETY: `ctx` points to a live `DirectHostRegistry` for the duration of this test.
        let reg = unsafe { &*(ctx as *const DirectHostRegistry) };
        reg.get_raw(interface_id, schema_hash, struct_size)
    }

    let surf = SurfaceToken::new(SurfaceId::new(7, 0), 3);
    let caps = GpuSurfaceCapabilities {
        supported: true,
        supports_iosurface: true,
        supports_d3d11_shared_handle: false,
        supports_dmabuf: false,
        supports_ahardware_buffer: false,
        supports_cpu_fallback: true,
        preferred_backing: GpuSurfaceBackingKind::Iosurface,
        reserved0: 0,
    };
    let host = MockHostState::new(caps, NvModStatus::Ok);
    let owned = box_gpu_surface_host_ops(Arc::clone(&host));
    let reg = DirectHostRegistry::new();
    assert_eq!(reg.register_owned(&owned), NvModStatus::Ok);

    let env = NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: size_of::<NvDirectHostEnv>() as u32,
        surface: surf,
        env_ctx: (&reg as *const DirectHostRegistry) as *mut c_void,
        get_host_ops: Some(resolve_from_reg),
        ..NvDirectHostEnv::EMPTY
    };

    let hub = GpuSurfaceFrameHub::new();
    assert_eq!(hub.host_capabilities(), None);

    // 1. `bind_direct_host_env(Some(env))` binds client + surface token and forwards frames.
    hub.bind_direct_host_env(Some(env));
    assert_eq!(hub.host_capabilities(), Some(caps));
    let lease = fake_gpu_lease(41, FrameBackingKind::Iosurface, 0xABCD, 12, 1);
    assert!(hub.publish_surface(41, lease));
    assert_eq!(host.gpu_frames.lock().expect("lock").len(), 1);
    assert_eq!(host.gpu_frames.lock().expect("lock")[0].surface_id, 41);

    // 2. `bind_direct_host_env(Some(EMPTY))` clears stale binding cleanly.
    hub.bind_direct_host_env(Some(NvDirectHostEnv::EMPTY));
    assert_eq!(hub.host_capabilities(), None);
    let lease2 = fake_gpu_lease(42, FrameBackingKind::Iosurface, 0xBEEF, 13, 2);
    assert!(hub.publish_surface(42, lease2));
    assert_eq!(host.gpu_frames.lock().expect("lock").len(), 1);

    // 3. Rebind then clear with `None`.
    hub.bind_direct_host_env(Some(env));
    assert_eq!(hub.host_capabilities(), Some(caps));
    hub.bind_direct_host_env(None);
    assert_eq!(hub.host_capabilities(), None);
    let lease3 = fake_gpu_lease(43, FrameBackingKind::Iosurface, 0xCAFE, 14, 3);
    assert!(hub.publish_surface(43, lease3));
    assert_eq!(host.gpu_frames.lock().expect("lock").len(), 1);

    assert!(reg.unregister(
        InterfaceId(nativeview_gpu_canvas::NV_MOD_GPU_SURFACE_SERVICE_ID.0),
        nativeview_gpu_canvas::NV_MOD_GPU_SURFACE_SCHEMA_HASH,
        owned.as_ptr().cast(),
    ));
}
