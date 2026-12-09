//! Zero-copy Linux Vulkan DMA-BUF render target (`DmaBufTarget`) and 3-slot (cap 4)
//! [`DmaBufPool`] bridging `wgpu` (Vulkan) -> native GTK4 (`GdkDmabufTextureBuilder`) / Qt /
//! Wayland hosts via [`ExternalFrameLease`] (`FrameBackingKind::DmaBuf`).

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{fence, AtomicUsize, Ordering};
use std::sync::Arc;

use ash::vk;
use nativeview_abi::external_frame::{
    NvFramePlane, NV_FRAME_FLAG_GPU_BACKED, NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_VERSION,
};
use nativeview_resources::external_frame::{
    ExternalFrame, ExternalFrameLease, FrameBackingKind, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer,
};

use crate::pool::{RingAcquirePlan, SurfaceRingState};

/// Canonical linear DRM format modifier (`DRM_FORMAT_MOD_LINEAR = 0`).
pub const DRM_FORMAT_MOD_LINEAR: u64 = 0;

struct OwnedFd(i32);

impl OwnedFd {
    #[inline]
    fn raw(&self) -> i32 {
        self.0
    }

    fn dup_cloexec(&self) -> Option<i32> {
        // SAFETY: `self.0` is an open file descriptor owned by this wrapper.
        let dup = unsafe { libc::fcntl(self.0, libc::F_DUPFD_CLOEXEC, 0) };
        (dup >= 0).then_some(dup)
    }
}

impl Drop for OwnedFd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            // SAFETY: `self.0` is exclusively owned by this wrapper.
            unsafe { libc::close(self.0) };
            self.0 = -1;
        }
    }
}

struct DmaBufLeaseCtx {
    fd: i32,
    refs: AtomicUsize,
    slot_active: Arc<AtomicUsize>,
}

unsafe extern "C" fn dmabuf_retain(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is a live `Box::into_raw(Box<DmaBufLeaseCtx>)`.
    let st = unsafe { &*(ctx as *const DmaBufLeaseCtx) };
    if st.refs.fetch_add(1, Ordering::Relaxed) > isize::MAX as usize {
        std::process::abort();
    }
}

unsafe extern "C" fn dmabuf_release(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is a live `Box::into_raw(Box<DmaBufLeaseCtx>)`.
    let st = unsafe { &*(ctx as *const DmaBufLeaseCtx) };
    if st.refs.fetch_sub(1, Ordering::Release) == 1 {
        fence(Ordering::Acquire);
        // SAFETY: last reference dropped; close duplicated DMA-BUF fd, release slot count, and reclaim box.
        let boxed = unsafe { Box::from_raw(ctx as *mut DmaBufLeaseCtx) };
        if boxed.fd >= 0 {
            unsafe { libc::close(boxed.fd) };
        }
        boxed.slot_active.fetch_sub(1, Ordering::Release);
    }
}

/// Zero-copy Vulkan DMA-BUF-backed `wgpu::Texture` (`BGRA8Unorm`, linear tiling).
pub struct DmaBufTarget {
    // Drop order is strictly declaration order: `view` -> `_texture` -> `dmabuf_fd`.
    view: wgpu::TextureView,
    _texture: wgpu::Texture,
    width: u32,
    height: u32,
    stride_bytes: u32,
    drm_modifier: u64,
    dmabuf_fd: OwnedFd,
    active_leases: Arc<AtomicUsize>,
}

// SAFETY: Linux file descriptors and `wgpu::Texture`/`TextureView` are safe to send/share.
unsafe impl Send for DmaBufTarget {}
// SAFETY: Shared access reads immutable metadata or calls thread-safe `fcntl(F_DUPFD_CLOEXEC)`.
unsafe impl Sync for DmaBufTarget {}

impl DmaBufTarget {
    /// Allocates an exportable linear `BGRA8Unorm` Vulkan `VkImage` + DMA-BUF fd on `device`.
    ///
    /// Returns `None` if `device` is not Vulkan-backed, lacks `VK_KHR_external_memory_fd`, or
    /// allocation/export fails.
    pub fn try_new(device: &wgpu::Device, width: u32, height: u32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        let min_row_bytes = w.checked_mul(4)?;
        let _total = (min_row_bytes as usize).checked_mul(h as usize)?;

        // SAFETY: Inspect `device`'s Vulkan HAL handle; returns `None` for non-Vulkan backends.
        let hal_dev = unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }?;
        let exts = hal_dev.enabled_device_extensions();
        if !exts.contains(&ash::khr::external_memory_fd::NAME)
            || !exts.contains(&ash::ext::external_memory_dma_buf::NAME)
        {
            return None;
        }

        let vk_device = hal_dev.raw_device();
        let vk_instance = hal_dev.shared_instance().raw_instance();
        let phys_dev = hal_dev.raw_physical_device();

        // Verify linear BGRA8 COLOR_ATTACHMENT|SAMPLED DMA-BUF export support before vkCreateImage.
        let mut ext_fmt_info = vk::PhysicalDeviceExternalImageFormatInfo::default()
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let fmt_info = vk::PhysicalDeviceImageFormatInfo2::default()
            .push_next(&mut ext_fmt_info)
            .format(vk::Format::B8G8R8A8_UNORM)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::LINEAR)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED);
        let mut ext_fmt_props = vk::ExternalImageFormatProperties::default();
        let mut fmt_props = vk::ImageFormatProperties2::default().push_next(&mut ext_fmt_props);
        // SAFETY: Valid instance, physical device, and output pNext chain.
        if unsafe {
            vk_instance.get_physical_device_image_format_properties2(
                phys_dev,
                &fmt_info,
                &mut fmt_props,
            )
        }
        .is_err()
        {
            return None;
        }
        let ext_features = ext_fmt_props
            .external_memory_properties
            .external_memory_features;
        if !ext_features.contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE) {
            return None;
        }

        let mut ext_img_info = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let img_info = vk::ImageCreateInfo::default()
            .push_next(&mut ext_img_info)
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::B8G8R8A8_UNORM)
            .extent(vk::Extent3D {
                width: w,
                height: h,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::LINEAR)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        // SAFETY: Valid Vulkan device and `ImageCreateInfo` with live `ext_img_info`.
        let vk_image = unsafe { vk_device.create_image(&img_info, None) }.ok()?;
        // SAFETY: `vk_image` was just created on `vk_device`.
        let mem_reqs = unsafe { vk_device.get_image_memory_requirements(vk_image) };
        // SAFETY: Valid instance and physical device handle.
        let mem_props = unsafe { vk_instance.get_physical_device_memory_properties(phys_dev) };

        let mem_type_idx = find_memory_type(
            &mem_props,
            mem_reqs.memory_type_bits,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )
        .or_else(|| {
            find_memory_type(
                &mem_props,
                mem_reqs.memory_type_bits,
                vk::MemoryPropertyFlags::empty(),
            )
        });
        let Some(mem_type_idx) = mem_type_idx else {
            // SAFETY: Clean up created `vk_image` on failure.
            unsafe { vk_device.destroy_image(vk_image, None) };
            return None;
        };

        let mut export_info = vk::ExportMemoryAllocateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut dedicated_info = vk::MemoryDedicatedAllocateInfo::default().image(vk_image);
        let alloc_info = vk::MemoryAllocateInfo::default()
            .push_next(&mut export_info)
            .push_next(&mut dedicated_info)
            .allocation_size(mem_reqs.size)
            .memory_type_index(mem_type_idx);

        // SAFETY: Valid allocation descriptors with live `pNext` chain.
        let Ok(vk_memory) = (unsafe { vk_device.allocate_memory(&alloc_info, None) }) else {
            // SAFETY: Clean up `vk_image` on allocation failure.
            unsafe { vk_device.destroy_image(vk_image, None) };
            return None;
        };

        // SAFETY: `vk_memory` satisfies `mem_reqs` for `vk_image`.
        if unsafe { vk_device.bind_image_memory(vk_image, vk_memory, 0) }.is_err() {
            // SAFETY: Clean up both `vk_memory` and `vk_image`.
            unsafe {
                vk_device.free_memory(vk_memory, None);
                vk_device.destroy_image(vk_image, None);
            }
            return None;
        }

        // SAFETY: `vk_image` uses `ImageTiling::LINEAR` with single color mip/layer.
        let subresource_layout = unsafe {
            vk_device.get_image_subresource_layout(
                vk_image,
                vk::ImageSubresource {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    array_layer: 0,
                },
            )
        };
        let Ok(stride_bytes) = u32::try_from(subresource_layout.row_pitch) else {
            // SAFETY: Clean up Vulkan resources on invalid stride.
            unsafe {
                vk_device.free_memory(vk_memory, None);
                vk_device.destroy_image(vk_image, None);
            }
            return None;
        };
        if stride_bytes < min_row_bytes || subresource_layout.offset != 0 {
            // SAFETY: Clean up Vulkan resources on invalid stride or unsupported non-zero plane offset.
            unsafe {
                vk_device.free_memory(vk_memory, None);
                vk_device.destroy_image(vk_image, None);
            }
            return None;
        }

        let ext_fd = ash::khr::external_memory_fd::Device::new(vk_instance, vk_device);
        let fd_info = vk::MemoryGetFdInfoKHR::default()
            .memory(vk_memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        // SAFETY: `vk_memory` was allocated with `DMA_BUF_EXT` export capability.
        let Ok(raw_fd) = (unsafe { ext_fd.get_memory_fd(&fd_info) }) else {
            // SAFETY: Clean up Vulkan resources on export failure.
            unsafe {
                vk_device.free_memory(vk_memory, None);
                vk_device.destroy_image(vk_image, None);
            }
            return None;
        };
        if raw_fd < 0 {
            // SAFETY: Clean up Vulkan resources on invalid fd.
            unsafe {
                vk_device.free_memory(vk_memory, None);
                vk_device.destroy_image(vk_image, None);
            }
            return None;
        }
        // SAFETY: `raw_fd` is a valid open file descriptor; set FD_CLOEXEC so child processes do not inherit it.
        let _ = unsafe { libc::fcntl(raw_fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        let dmabuf_fd = OwnedFd(raw_fd);

        let extent = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("nv_gpu_canvas_dmabuf"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUses::COLOR_TARGET | wgpu::TextureUses::RESOURCE,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
            view_formats: Vec::new(),
        };
        let wgpu_desc = wgpu::TextureDescriptor {
            label: Some("nv_gpu_canvas_dmabuf"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        };

        // SAFETY: Transfers ownership of `vk_image` and dedicated `vk_memory` to `wgpu-hal`
        // (`drop_callback = None`, `TextureMemory::Dedicated(vk_memory)`), so `wgpu` destroys the
        // image and frees the memory safely after GPU work completes.
        let texture = unsafe {
            let hal_tex = hal_dev.texture_from_raw(
                vk_image,
                &hal_desc,
                None,
                wgpu::hal::vulkan::TextureMemory::Dedicated(vk_memory),
            );
            drop(hal_dev);
            device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                hal_tex,
                &wgpu_desc,
                wgpu::TextureUses::UNINITIALIZED,
                false,
            )
        };
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Some(Self {
            view,
            _texture: texture,
            width: w,
            height: h,
            stride_bytes,
            drm_modifier: DRM_FORMAT_MOD_LINEAR,
            dmabuf_fd,
            active_leases: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Returns `true` while at least one exported [`ExternalFrameLease`] for this target is still alive.
    #[must_use]
    #[inline]
    pub fn is_in_use(&self) -> bool {
        self.active_leases.load(Ordering::Acquire) > 0
    }

    /// Returns the render target width in physical pixels.
    #[must_use]
    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Returns the render target height in physical pixels.
    #[must_use]
    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Returns the exported DMA-BUF file descriptor owned by this target.
    #[must_use]
    #[inline]
    pub fn raw_fd(&self) -> i32 {
        self.dmabuf_fd.raw()
    }

    /// Returns the DRM format modifier (`DRM_FORMAT_MOD_LINEAR = 0`).
    #[must_use]
    #[inline]
    pub fn drm_modifier(&self) -> u64 {
        self.drm_modifier
    }

    /// Returns the `wgpu::TextureView` to attach as a render-pass color target.
    #[must_use]
    #[inline]
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Creates a retained zero-copy [`ExternalFrameLease`] owning a duplicated `CLOEXEC` DMA-BUF fd.
    pub fn to_external_frame_lease(
        &self,
        surface_id: u32,
        frame_seq: u64,
    ) -> Result<ExternalFrameLease, String> {
        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        planes[0] = NvFramePlane {
            offset: 0,
            stride_bytes: self.stride_bytes,
            pixel_stride: 4,
            _pad: 0,
        };
        let mut frame = ExternalFrame {
            version: NV_VIDEO_FRAME_VERSION,
            plane_count: 1,
            pixel_format: FramePixelFormat::Bgra8 as u8,
            color_space: FrameColorSpace::Srgb as u8,
            transfer: FrameTransfer::Srgb as u8,
            color_range: FrameColorRange::Full as u8,
            flags: NV_FRAME_FLAG_GPU_BACKED,
            _pad0: 0,
            width: self.width,
            height: self.height,
            rotation_deg: 0,
            _pad1: 0,
            source_id: surface_id,
            timestamp_ns: frame_seq.saturating_mul(16_666_667),
            frame_seq,
            planes,
            backing_kind: FrameBackingKind::DmaBuf as u8,
            _pad2: [0; 3],
            raw_handle: self.dmabuf_fd.raw() as u64,
            aux_handle: self.drm_modifier,
            lease_ctx: ptr::null_mut(),
            retain_fn: Some(dmabuf_retain),
            release_fn: Some(dmabuf_release),
            map_cpu_fn: None,
            unmap_cpu_fn: None,
            _reserved_ptr: ptr::null_mut(),
        };
        frame
            .validate()
            .map_err(|e| format!("ExternalFrame::validate(DmaBuf) failed: {e:?}"))?;

        let dup_fd = self
            .dmabuf_fd
            .dup_cloexec()
            .ok_or_else(|| "fcntl(F_DUPFD_CLOEXEC) failed for DMA-BUF surface".to_owned())?;
        self.active_leases.fetch_add(1, Ordering::AcqRel);
        frame.raw_handle = dup_fd as u64;
        frame.lease_ctx = Box::into_raw(Box::new(DmaBufLeaseCtx {
            fd: dup_fd,
            refs: AtomicUsize::new(1),
            slot_active: Arc::clone(&self.active_leases),
        })) as *mut c_void;

        // SAFETY: `frame` transfers one duplicated DMA-BUF fd with symmetric callbacks.
        unsafe { ExternalFrameLease::from_raw_owned(frame) }
            .map_err(|e| format!("ExternalFrameLease::from_raw_owned(DmaBuf) failed: {e:?}"))
    }
}

fn find_memory_type(
    props: &vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
    required: vk::MemoryPropertyFlags,
) -> Option<u32> {
    for i in 0..props.memory_type_count {
        let supported = (type_bits & (1u32 << i)) != 0;
        let flags = props.memory_types[i as usize].property_flags;
        if supported && flags.contains(required) {
            return Some(i);
        }
    }
    None
}

/// 3-slot (cap 4) ring pool of [`DmaBufTarget`] render targets for Linux Vulkan/GTK4/Qt hosts.
pub struct DmaBufPool {
    slots: Vec<DmaBufTarget>,
    ring: SurfaceRingState,
}

impl Default for DmaBufPool {
    fn default() -> Self {
        Self::new()
    }
}

impl DmaBufPool {
    /// Creates an empty pool configured for 3 steady-state slots (cap 4).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: Vec::new(),
            ring: SurfaceRingState::new(),
        }
    }

    /// Returns the number of currently allocated DMA-BUF targets.
    #[must_use]
    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` when no targets are allocated.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Clears all pooled targets and resets dimensions.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.ring.reset();
    }

    /// Acquires the next [`DmaBufTarget`] in the 3-slot ring for `(width, height)`.
    pub fn acquire(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Option<&DmaBufTarget> {
        let w = width.max(1);
        let h = height.max(1);
        if self.ring.prepare_dimensions(w, h) {
            self.slots.clear();
        }
        match self
            .ring
            .plan_acquire(self.slots.len(), |idx| self.slots[idx].is_in_use())
        {
            RingAcquirePlan::AllocateNew => {
                let target = DmaBufTarget::try_new(device, w, h)?;
                let idx = self.slots.len();
                self.slots.push(target);
                self.ring.record_allocated(self.slots.len());
                self.slots.get(idx)
            }
            RingAcquirePlan::Reuse(idx) => self.slots.get(idx),
        }
    }
}
