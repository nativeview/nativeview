//! Direct-FFI specification for the cross-platform `GpuSurface` external-texture host service
//! (`namespace = "gpu_canvas"`, `surface_scoped = true`).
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
        /// Pixels in ordinary memory, uploaded by the host. Works on every platform.
        CpuBuffer = 0,
        /// An `IOSurface` shared with the GPU (Apple platforms).
        Iosurface = 1,
        /// An `AHardwareBuffer` (Android).
        AndroidHardwareBuffer = 3,
        /// A Direct3D 11 shared texture handle (Windows).
        D3d11SharedHandle = 4,
        /// A DMA-BUF file descriptor (Linux).
        DmaBuf = 5,
    }

    /// Packed 8-bit color pixel format matching `nativeview_abi::FramePixelFormat`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum GpuSurfacePixelFormat {
        /// 4 bytes per pixel in blue, green, red, alpha order, 8 bits each.
        Bgra8 = 0,
        /// 4 bytes per pixel in red, green, blue, alpha order, 8 bits each.
        Rgba8 = 1,
    }

    /// What the host can show on a `GpuSurface`. Returned by `capabilities`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct GpuSurfaceCapabilities {
        /// `true` if this host can show `GpuSurface` frames; `false` means no other flag applies.
        #[offset(0)]
        pub supported: bool,
        /// `true` if frames backed by `IOSurface` can be shown, e.g. `true` on macOS.
        #[offset(1)]
        pub supports_iosurface: bool,
        /// `true` if Direct3D 11 shared handles can be shown, e.g. `true` on Windows.
        #[offset(2)]
        pub supports_d3d11_shared_handle: bool,
        /// `true` if DMA-BUF frames can be shown, e.g. `true` on Linux.
        #[offset(3)]
        pub supports_dmabuf: bool,
        /// `true` if `AHardwareBuffer` frames can be shown, e.g. `true` on Android.
        #[offset(4)]
        pub supports_ahardware_buffer: bool,
        /// `true` if frames given as CPU pixel bytes can be shown.
        #[offset(5)]
        pub supports_cpu_fallback: bool,
        /// The backing kind the host handles best, e.g. `Iosurface` on macOS.
        #[offset(6)]
        pub preferred_backing: GpuSurfaceBackingKind,
        /// Reserved; always `0`.
        #[offset(7)]
        pub reserved0: u8,
    }

    /// Describes a frame whose pixels are passed as bytes to `publish_cpu_frame`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 32)]
    pub struct CpuFrameDescriptor {
        /// Id of the `GpuSurface` this frame is for, e.g. `7`.
        #[offset(0)]
        pub surface_id: u32,
        /// Frame width in pixels, e.g. `1920`.
        #[offset(4)]
        pub width: u32,
        /// Frame height in pixels, e.g. `1080`.
        #[offset(8)]
        pub height: u32,
        /// Bytes from the start of one pixel row to the next, at least `width * 4`, e.g. `7680`.
        #[offset(12)]
        pub stride_bytes: u32,
        /// Byte order of the pixels, e.g. `Bgra8`.
        #[offset(16)]
        pub pixel_format: GpuSurfacePixelFormat,
        /// Reserved; always `0`.
        #[offset(17)]
        pub reserved0: u8,
        /// Reserved; always `0`.
        #[offset(18)]
        pub reserved1: u16,
        /// Reserved; always `0`.
        #[offset(20)]
        pub reserved2: u32,
        /// Frame counter that increases with each frame, e.g. `1200`.
        #[offset(24)]
        pub frame_seq: u64,
    }

    /// Describes a frame that already lives in GPU memory, passed to `publish_gpu_frame`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 48)]
    pub struct GpuFrameDescriptor {
        /// Id of the `GpuSurface` this frame is for, e.g. `7`.
        #[offset(0)]
        pub surface_id: u32,
        /// Frame width in pixels, e.g. `1920`.
        #[offset(4)]
        pub width: u32,
        /// Frame height in pixels, e.g. `1080`.
        #[offset(8)]
        pub height: u32,
        /// Bytes from the start of one pixel row to the next, at least `width * 4`, e.g. `7680`.
        /// On Apple, `0` uses the IOSurface's own bytes-per-row.
        #[offset(12)]
        pub stride_bytes: u32,
        /// What kind of GPU object `raw_handle` is, e.g. `Iosurface`.
        #[offset(16)]
        pub backing_kind: GpuSurfaceBackingKind,
        /// Byte order of the pixels, e.g. `Bgra8`.
        #[offset(17)]
        pub pixel_format: GpuSurfacePixelFormat,
        /// Frame flag bits copied from the source frame; `0` means no flags set.
        #[offset(18)]
        pub flags: u16,
        /// Reserved; always `0`.
        #[offset(20)]
        pub reserved: u32,
        /// Frame counter that increases with each frame, e.g. `1200`.
        #[offset(24)]
        pub frame_seq: u64,
        /// The platform GPU handle (see `backing_kind`), valid only during the call, e.g. `0x1F40`.
        #[offset(32)]
        pub raw_handle: u64,
        /// Second platform value; `0` when unused. On Apple an `IOSurfaceID`, which hosts look
        /// up with `IOSurfaceLookup` before falling back to `raw_handle`; on Linux the DMA-BUF
        /// DRM format modifier.
        #[offset(40)]
        pub aux_handle: u64,
    }

    /// Cross-platform GPU external-surface presentation service.
    #[nv_hybrid_module(
        name = "GpuSurface",
        binding = "direct",
        impl = "host",
        interface_id = 0x0020,
        surface_scoped = true
    )]
    pub trait GpuSurfaceSpec {
        /// Returns which backing kinds this host can show; see [`GpuSurfaceCapabilities`].
        fn capabilities(&self) -> Result<GpuSurfaceCapabilities, NvModStatus>;
        /// Shows a GPU-resident frame on surface `frame.surface_id` without copying pixels.
        /// Returns `Err` if the host cannot import this backing kind.
        ///
        /// `frame.raw_handle` is only valid during this call. Hosts must take their own reference
        /// before returning (`IOSurfaceLookup` of `aux_handle` or `CFRetain`, `DuplicateHandle`,
        /// `fcntl(F_DUPFD_CLOEXEC)`, `AHardwareBuffer_acquire`).
        fn publish_gpu_frame(&self, frame: GpuFrameDescriptor) -> Result<(), NvModStatus>;
        /// Shows a frame whose pixels are passed in `pixels` (RGBA8 or BGRA8), for hosts or
        /// frames that cannot use GPU import. Returns `Err` if the frame is rejected.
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
