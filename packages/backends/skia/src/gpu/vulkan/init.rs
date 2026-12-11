//! Offscreen and native-window `VulkanSwapchain` constructors (`--features skia-vulkan`).

use std::mem::ManuallyDrop;

use ash::vk as ash_vk;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::guards::{
    DeviceGuard, InstanceGuard, SurfaceGuard, SwapchainGuard, SyncObjectsGuard, VulkanDeviceOwner,
    VulkanWindowState,
};
use super::pipeline_cache::VulkanPipelineCache;
use super::setup::{
    create_device, create_instance, create_skia_vulkan_context, create_sync_objects,
    create_vk_surface, create_vk_swapchain, load_vulkan_entry, pick_physical_device,
    required_surface_extensions, SkiaVulkanContextParams, VkSwapchainParams,
};
use super::{VulkanNativeSwapchain, VulkanSwapchain, VulkanSwapchainConfig};
use crate::gpu::ganesh::create_ganesh_offscreen_surface;
use crate::gpu::{GpuSurfaceConfig, GpuSurfaceError};

impl VulkanSwapchain {
    /// Creates an offscreen Vulkan GPU context and VRAM-backed Skia render target.
    pub fn new_offscreen(config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
        let vk_cfg = VulkanSwapchainConfig::from_surface_config(config)?;
        let entry = load_vulkan_entry()?;
        let (instance, instance_exts) = create_instance(&entry, &[])?;
        let instance_guard = InstanceGuard::new(instance);
        let (physical_device, queue_family_index) =
            pick_physical_device(instance_guard.get(), None, &[])?;
        let (device, queue, device_exts, external_caps) =
            create_device(instance_guard.get(), physical_device, queue_family_index, &[])?;
        let device_guard = DeviceGuard::new(device);
        let mut direct_context = create_skia_vulkan_context(&SkiaVulkanContextParams {
            entry: &entry,
            instance: instance_guard.get(),
            physical_device,
            device: device_guard.get(),
            queue,
            queue_family_index,
            instance_exts: &instance_exts,
            device_exts: &device_exts,
            sampler_ycbcr_conversion: external_caps.sampler_ycbcr_conversion,
        })?;
        let surface = match create_ganesh_offscreen_surface(
            &mut direct_context,
            vk_cfg.extent,
            "Vulkan",
        ) {
            Ok(s) => s,
            Err(err) => {
                direct_context.release_resources_and_abandon();
                drop(direct_context);
                return Err(err);
            }
        };
        let pipeline_cache =
            VulkanPipelineCache::load(instance_guard.get(), physical_device, device_guard.get());
        Ok(Self::new(
            VulkanNativeSwapchain::new_raw(
                Some(surface),
                direct_context,
                pipeline_cache,
                None,
                queue,
                queue_family_index,
                physical_device,
                external_caps,
                VulkanDeviceOwner {
                    device: device_guard.disarm(),
                    instance: instance_guard.disarm(),
                    entry: ManuallyDrop::new(entry),
                    skip_destroy: false,
                    context_lost: false,
                    #[cfg(test)]
                    leaked_flag: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                },
            ),
            vk_cfg.extent,
        ))
    }

    /// Creates a Vulkan `VkSurfaceKHR` + `VkSwapchainKHR` attached to a native window handle
    /// with explicit semaphore acquire/signal synchronization and `PRESENT_SRC_KHR` transitions.
    pub fn from_window<W: HasWindowHandle + HasDisplayHandle>(
        window: &W,
        config: GpuSurfaceConfig,
    ) -> Result<Self, GpuSurfaceError> {
        let vk_cfg = VulkanSwapchainConfig::from_surface_config(config)?;
        let win_handle = window
            .window_handle()
            .map_err(|e| GpuSurfaceError::WindowHandleError(e.to_string()))?;
        let disp_handle = window
            .display_handle()
            .map_err(|e| GpuSurfaceError::WindowHandleError(e.to_string()))?;

        let entry = load_vulkan_entry()?;
        let surface_exts = required_surface_extensions(disp_handle.as_raw())?;
        let (instance, instance_exts) = create_instance(&entry, &surface_exts)?;
        let instance_guard = InstanceGuard::new(instance);
        let surface_loader = ash::khr::surface::Instance::new(&entry, instance_guard.get());
        let surface_khr = create_vk_surface(
            &entry,
            instance_guard.get(),
            disp_handle.as_raw(),
            win_handle.as_raw(),
        )?;
        let surface_guard = SurfaceGuard::new(&surface_loader, surface_khr);

        let swapchain_ext = ash::khr::swapchain::NAME;
        let (physical_device, queue_family_index) = pick_physical_device(
            instance_guard.get(),
            Some((&surface_loader, surface_guard.get())),
            &[swapchain_ext],
        )?;
        let (device, queue, device_exts, external_caps) = create_device(
            instance_guard.get(),
            physical_device,
            queue_family_index,
            &[swapchain_ext],
        )?;
        let device_guard = DeviceGuard::new(device);

        let swapchain_loader =
            ash::khr::swapchain::Device::new(instance_guard.get(), device_guard.get());
        let created = create_vk_swapchain(&VkSwapchainParams {
            surface_loader: &surface_loader,
            swapchain_loader: &swapchain_loader,
            physical_device,
            surface: surface_guard.get(),
            extent: vk_cfg.extent,
            vsync: vk_cfg.vsync,
            requested_images: vk_cfg.min_image_count,
            old_swapchain: ash_vk::SwapchainKHR::null(),
        })?;
        let swapchain_guard = SwapchainGuard::new(&swapchain_loader, created.swapchain);

        let sync_frames = create_sync_objects(device_guard.get(), vk_cfg.frames_in_flight)?;
        let sync_guard = SyncObjectsGuard(device_guard.get(), sync_frames);
        let direct_context = create_skia_vulkan_context(&SkiaVulkanContextParams {
            entry: &entry,
            instance: instance_guard.get(),
            physical_device,
            device: device_guard.get(),
            queue,
            queue_family_index,
            instance_exts: &instance_exts,
            device_exts: &device_exts,
            sampler_ycbcr_conversion: external_caps.sampler_ycbcr_conversion,
        })?;

        let pipeline_cache =
            VulkanPipelineCache::load(instance_guard.get(), physical_device, device_guard.get());
        let sync_frames = sync_guard.disarm();
        let swapchain_khr = swapchain_guard.disarm();
        let device = device_guard.disarm();
        let surface_khr = surface_guard.disarm();
        let instance = instance_guard.disarm();

        Ok(Self::new(
            VulkanNativeSwapchain::new_raw(
                None,
                direct_context,
                pipeline_cache,
                Some(Box::new(VulkanWindowState {
                    device: device.clone(),
                    surface_loader,
                    swapchain_loader,
                    surface_khr,
                    swapchain_khr: Some(swapchain_khr),
                    images: created.images,
                    vk_extent: created.extent,
                    format: created.format,
                    color_type: created.color_type,
                    sync_frames,
                    current_sync: 0,
                    active_image_index: None,
                    swapchain_dirty: false,
                    vsync: vk_cfg.vsync,
                    min_image_count: vk_cfg.min_image_count,
                    context_lost: false,
                })),
                queue,
                queue_family_index,
                physical_device,
                external_caps,
                VulkanDeviceOwner {
                    device,
                    instance,
                    entry: ManuallyDrop::new(entry),
                    skip_destroy: false,
                    context_lost: false,
                    #[cfg(test)]
                    leaked_flag: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                },
            ),
            vk_cfg.extent,
        ))
    }
}
