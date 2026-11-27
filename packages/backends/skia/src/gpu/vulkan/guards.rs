//! Scope-bound RAII drop guards that cleanly release partially initialized Vulkan handles on
//! early initialization errors (`--features skia-vulkan`).

use ash::vk as ash_vk;
use skia_safe::ColorType;

use super::setup::{destroy_sync_objects, FrameSyncObjects};

/// Owns `VkSurfaceKHR`, `VkSwapchainKHR`, and per-frame sync primitives.
///
/// Placed AFTER `surface` and `direct_context` and BEFORE `VulkanDeviceOwner` so Rust drops
/// Skia's `Surface` and `DirectContext` strictly BEFORE destroying swapchain/surface handles,
/// and destroys those handles strictly BEFORE `vkDestroyDevice`/`vkDestroyInstance`.
pub(super) struct VulkanWindowState {
    pub(super) device: ash::Device,
    pub(super) surface_loader: ash::khr::surface::Instance,
    pub(super) swapchain_loader: ash::khr::swapchain::Device,
    pub(super) surface_khr: ash_vk::SurfaceKHR,
    pub(super) swapchain_khr: Option<ash_vk::SwapchainKHR>,
    pub(super) images: Vec<ash_vk::Image>,
    pub(super) vk_extent: ash_vk::Extent2D,
    pub(super) format: ash_vk::Format,
    pub(super) color_type: ColorType,
    pub(super) sync_frames: Vec<FrameSyncObjects>,
    pub(super) current_sync: usize,
    pub(super) active_image_index: Option<u32>,
    pub(super) swapchain_dirty: bool,
    pub(super) vsync: bool,
    pub(super) min_image_count: u32,
}

impl Drop for VulkanWindowState {
    fn drop(&mut self) {
        // SAFETY: Earlier fields of `VulkanNativeSwapchain` already flushed, waited idle,
        // dropped every Skia `Surface` and `DirectContext`, while `VulkanDeviceOwner` (last
        // field) still holds `device` and `instance` alive.
        unsafe {
            let _ = self.device.device_wait_idle();
            destroy_sync_objects(&self.device, &self.sync_frames);
            self.sync_frames.clear();
            if let Some(sc) = self.swapchain_khr.take() {
                self.swapchain_loader.destroy_swapchain(sc, None);
            }
            self.surface_loader.destroy_surface(self.surface_khr, None);
        }
    }
}

/// Owns `VkDevice`, `VkInstance`, and `ash::Entry` as the **last** field of
/// [`super::VulkanNativeSwapchain`] so `vkDestroyDevice` / `vkDestroyInstance` ALWAYS run
/// strictly AFTER every Skia `Surface`, `DirectContext`, swapchain, and `VkSurfaceKHR` drop.
pub(super) struct VulkanDeviceOwner {
    pub(super) device: ash::Device,
    pub(super) instance: ash::Instance,
    pub(super) _entry: ash::Entry,
}

impl Drop for VulkanDeviceOwner {
    fn drop(&mut self) {
        // SAFETY: All Skia surfaces, `DirectContext`, and child Vulkan objects live in
        // earlier fields of `VulkanNativeSwapchain` and have already been dropped.
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

pub(super) struct InstanceGuard(pub(super) Option<ash::Instance>);

impl InstanceGuard {
    pub(super) fn get(&self) -> &ash::Instance {
        self.0.as_ref().expect("InstanceGuard active")
    }

    pub(super) fn disarm(mut self) -> ash::Instance {
        self.0.take().expect("InstanceGuard active")
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if let Some(instance) = self.0.take() {
            // SAFETY: Partial initialization failed before ownership transfer; child handles dropped first.
            unsafe { instance.destroy_instance(None) };
        }
    }
}

pub(super) struct SurfaceGuard<'a>(
    pub(super) &'a ash::khr::surface::Instance,
    pub(super) Option<ash_vk::SurfaceKHR>,
);

impl SurfaceGuard<'_> {
    pub(super) fn get(&self) -> ash_vk::SurfaceKHR {
        self.1.expect("SurfaceGuard active")
    }

    pub(super) fn disarm(mut self) -> ash_vk::SurfaceKHR {
        self.1.take().expect("SurfaceGuard active")
    }
}

impl Drop for SurfaceGuard<'_> {
    fn drop(&mut self) {
        if let Some(surface) = self.1.take() {
            // SAFETY: Partial initialization failed; `surface` belongs to `self.0` and outlives swapchain.
            unsafe { self.0.destroy_surface(surface, None) };
        }
    }
}

pub(super) struct DeviceGuard(pub(super) Option<ash::Device>);

impl DeviceGuard {
    pub(super) fn get(&self) -> &ash::Device {
        self.0.as_ref().expect("DeviceGuard active")
    }

    pub(super) fn disarm(mut self) -> ash::Device {
        self.0.take().expect("DeviceGuard active")
    }
}

impl Drop for DeviceGuard {
    fn drop(&mut self) {
        if let Some(device) = self.0.take() {
            // SAFETY: Partial initialization failed; all child device objects dropped first.
            unsafe { device.destroy_device(None) };
        }
    }
}

pub(super) struct SwapchainGuard<'a>(
    pub(super) &'a ash::khr::swapchain::Device,
    pub(super) Option<ash_vk::SwapchainKHR>,
);

impl SwapchainGuard<'_> {
    pub(super) fn disarm(mut self) -> ash_vk::SwapchainKHR {
        self.1.take().expect("SwapchainGuard active")
    }
}

impl Drop for SwapchainGuard<'_> {
    fn drop(&mut self) {
        if let Some(sc) = self.1.take() {
            // SAFETY: Partial initialization failed; swapchain has no live images wrapped by Skia.
            unsafe { self.0.destroy_swapchain(sc, None) };
        }
    }
}

pub(super) struct SyncObjectsGuard<'a>(
    pub(super) &'a ash::Device,
    pub(super) Vec<FrameSyncObjects>,
);

impl SyncObjectsGuard<'_> {
    pub(super) fn disarm(mut self) -> Vec<FrameSyncObjects> {
        std::mem::take(&mut self.1)
    }
}

impl Drop for SyncObjectsGuard<'_> {
    fn drop(&mut self) {
        if !self.1.is_empty() {
            destroy_sync_objects(self.0, &self.1);
            self.1.clear();
        }
    }
}
