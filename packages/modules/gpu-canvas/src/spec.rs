//! Direct-FFI specification for the cross-platform `GpuSurface` external-texture host service
//! (`namespace = "gpu_canvas"`, `interface_id = 0x0020`, `surface_scoped = true`).
//!
//! Single-sourced via `#[nativeview_hybrid_spec]`: `cargo xtask codegen abi` emits C/C++, Swift,
//! Kotlin/JNI, TypeScript, and Dart host bindings directly from this file.

#[allow(missing_docs)]
#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "gpu_canvas")]
pub mod ffi {
    /// Native GPU or CPU backing handle kind supported by `GpuSurface` (discriminants match
    /// `nativeview_abi::FrameBackingKind`).
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum GpuSurfaceBackingKind {
        CpuBuffer = 0,
        Iosurface = 1,
        AndroidHardwareBuffer = 3,
        D3d11SharedHandle = 4,
        DmaBuf = 5,
    }

    /// Packed 8-bit color pixel format matching `nativeview_abi::FramePixelFormat`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum GpuSurfacePixelFormat {
        Bgra8 = 0,
        Rgba8 = 1,
    }

    /// 8-byte C-ABI POD capability advertisement (zero heap allocation).
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct GpuSurfaceCapabilities {
        #[offset(0)]
        pub supported: bool,
        #[offset(1)]
        pub supports_iosurface: bool,
        #[offset(2)]
        pub supports_d3d11_shared_handle: bool,
        #[offset(3)]
        pub supports_dmabuf: bool,
        #[offset(4)]
        pub supports_ahardware_buffer: bool,
        #[offset(5)]
        pub supports_cpu_fallback: bool,
        #[offset(6)]
        pub preferred_backing: GpuSurfaceBackingKind,
        #[offset(7)]
        pub reserved0: u8,
    }

    /// 32-byte C-ABI POD CPU frame metadata header paired with pixel bytes in [`GpuSurfaceSpec::publish_cpu_frame`].
    #[repr(C)]
    #[nv_hybrid_struct(size = 32)]
    pub struct CpuFrameDescriptor {
        #[offset(0)]
        pub surface_id: u32,
        #[offset(4)]
        pub width: u32,
        #[offset(8)]
        pub height: u32,
        #[offset(12)]
        pub stride_bytes: u32,
        #[offset(16)]
        pub pixel_format: GpuSurfacePixelFormat,
        #[offset(17)]
        pub reserved0: u8,
        #[offset(18)]
        pub reserved1: u16,
        #[offset(20)]
        pub reserved2: u32,
        #[offset(24)]
        pub frame_seq: u64,
    }

    /// 48-byte C-ABI POD zero-copy GPU frame descriptor passed by value (zero heap allocation).
    #[repr(C)]
    #[nv_hybrid_struct(size = 48)]
    pub struct GpuFrameDescriptor {
        #[offset(0)]
        pub surface_id: u32,
        #[offset(4)]
        pub width: u32,
        #[offset(8)]
        pub height: u32,
        #[offset(12)]
        pub stride_bytes: u32,
        #[offset(16)]
        pub backing_kind: GpuSurfaceBackingKind,
        #[offset(17)]
        pub pixel_format: GpuSurfacePixelFormat,
        #[offset(18)]
        pub flags: u16,
        #[offset(20)]
        pub reserved: u32,
        #[offset(24)]
        pub frame_seq: u64,
        #[offset(32)]
        pub raw_handle: u64,
        #[offset(40)]
        pub aux_handle: u64,
    }

    /// Cross-platform GPU external-surface presentation service (`interface_id = 0x0020`).
    #[nv_hybrid_module(
        name = "GpuSurface",
        binding = "direct",
        impl = "host",
        interface_id = 0x0020,
        surface_scoped = true
    )]
    pub trait GpuSurfaceSpec {
        /// Returns the host's native GPU surface capabilities (8-byte POD, 0-alloc).
        fn capabilities(&self) -> Result<GpuSurfaceCapabilities, NvModStatus>;
        /// Publishes a zero-copy GPU-backed frame handle for `frame.surface_id` (48-byte POD, 0-alloc).
        ///
        /// Lifetime contract: `frame.raw_handle` is borrowed for the synchronous duration of this call;
        /// hosts MUST synchronously acquire an OS-kernel-owned reference (`IOSurfaceLookup`/`CFRetain`,
        /// `DuplicateHandle`, `fcntl(F_DUPFD_CLOEXEC)`, `AHardwareBuffer_acquire`) before returning.
        fn publish_gpu_frame(&self, frame: GpuFrameDescriptor) -> Result<(), NvModStatus>;
        /// Publishes a CPU-backed RGBA8/BGRA8 frame payload when zero-copy GPU import is unavailable.
        fn publish_cpu_frame(
            &self,
            frame: CpuFrameDescriptor,
            pixels: Vec<u8>,
        ) -> Result<(), NvModStatus>;
        /// Releases any host-side cached texture/layer resources bound to `surface_id`.
        fn remove_surface(&self, surface_id: u32) -> Result<(), NvModStatus>;
    }
}
pub use ffi::*;
