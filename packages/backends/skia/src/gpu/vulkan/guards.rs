//! Scope-bound RAII drop guards that cleanly release partially initialized Vulkan handles on
//! early initialization errors (`--features skia-vulkan`).

use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex};

use ash::vk as ash_vk;
use skia_safe::ColorType;

use super::errors::classify_vk_present_err;
use super::setup::{destroy_sync_objects, FrameSyncObjects};
use crate::gpu::async_retirement::{
    AsyncRetirementWorker, FenceWaitDriver, FenceWaitOutcome, GpuDropToken,
};
use crate::gpu::GpuSurfaceError;

const MAX_POOLED_RETIREMENT_FENCES: usize = 8;
const VK_RETIRE_WAIT_SLICE_NS: u64 = 10_000_000;

struct VkRetirementDriver {
    device: ash::Device,
    free_fences: Arc<Mutex<Vec<ash_vk::Fence>>>,
}

impl FenceWaitDriver for VkRetirementDriver {
    type Fence = ash_vk::Fence;

    fn wait_fence(&mut self, ticket: u64, fence: &ash_vk::Fence) -> FenceWaitOutcome {
        // SAFETY: `fence` is exclusively owned by this retirement worker until recycled/destroyed;
        // `self.device` stays alive until `VulkanRetirementPool::shutdown()` joins this thread.
        match unsafe { self.device.wait_for_fences(&[*fence], true, VK_RETIRE_WAIT_SLICE_NS) } {
            Ok(()) => FenceWaitOutcome::Completed(ticket),
            Err(ash_vk::Result::TIMEOUT) => FenceWaitOutcome::Pending,
            Err(_) => FenceWaitOutcome::DeviceLost,
        }
    }

    fn recycle_fence(&mut self, fence: ash_vk::Fence) {
        // SAFETY: `fence` just signaled and is uniquely owned here.
        if unsafe { self.device.reset_fences(&[fence]) }.is_ok() {
            let mut pool = self.free_fences.lock().unwrap_or_else(|e| e.into_inner());
            if pool.len() < MAX_POOLED_RETIREMENT_FENCES {
                pool.push(fence);
                return;
            }
        }
        // SAFETY: fence not pooled; destroy while `self.device` is live.
        unsafe { self.device.destroy_fence(fence, None) };
    }

    fn discard_fence(&mut self, fence: ash_vk::Fence) {
        // SAFETY: `fence` is uniquely owned by this worker and `self.device` is still live.
        unsafe { self.device.destroy_fence(fence, None) };
    }
}

/// Push-based asynchronous Vulkan retirement worker with its own isolated `VkFence` pool
/// (never touches `FrameSyncObjects::in_flight`, eliminating `vkWaitForFences`/`vkResetFences` races).
pub(super) struct VulkanRetirementPool {
    worker: Option<AsyncRetirementWorker<ash_vk::Fence>>,
    free_fences: Arc<Mutex<Vec<ash_vk::Fence>>>,
}

impl VulkanRetirementPool {
    pub(super) fn new() -> Self {
        Self {
            worker: None,
            free_fences: Arc::new(Mutex::new(Vec::new())),
        }
    }

    #[inline]
    pub(super) fn completed_ticket(&self) -> u64 {
        self.worker.as_ref().map_or(0, AsyncRetirementWorker::completed_ticket)
    }

    #[inline]
    pub(super) fn is_device_lost(&self) -> bool {
        self.worker.as_ref().is_some_and(AsyncRetirementWorker::is_device_lost)
    }

    /// Submits a dedicated retirement fence on `queue` and hands `(ticket, fence, batch)` to the
    /// background worker. On any error, returns `batch` back to the caller so the caller can wait
    /// for GPU idle BEFORE dropping `VulkanTextureHandles` (preventing GPU UAF and `VkFence` leaks).
    pub(super) fn submit_and_enqueue(
        &mut self,
        device: &ash::Device,
        queue: ash_vk::Queue,
        ticket: u64,
        batch: Vec<GpuDropToken>,
    ) -> Result<(), (GpuSurfaceError, Vec<GpuDropToken>)> {
        if self.is_device_lost() {
            return Err((classify_vk_present_err(ash_vk::Result::ERROR_DEVICE_LOST, "vkRetirementWorker"), batch));
        }
        let pooled = self.free_fences.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let fence = match pooled {
            Some(f) => f,
            // SAFETY: `device` is a live Vulkan logical device.
            None => match unsafe { device.create_fence(&ash_vk::FenceCreateInfo::default(), None) } {
                Ok(f) => f,
                Err(e) => return Err((classify_vk_present_err(e, "vkCreateFence(retire)"), batch)),
            },
        };
        // SAFETY: `queue` and `fence` belong to `device`; empty submit completes after prior draws.
        if let Err(e) = unsafe { device.queue_submit(queue, &[], fence) } {
            // SAFETY: `fence` was not submitted; destroy immediately while `device` is live.
            unsafe { device.destroy_fence(fence, None) };
            return Err((classify_vk_present_err(e, "vkQueueSubmit(retire)"), batch));
        }
        if self.worker.is_none() {
            self.worker = AsyncRetirementWorker::spawn(
                "nv-vk-retire",
                VkRetirementDriver { device: device.clone(), free_fences: Arc::clone(&self.free_fences) },
                None,
            );
        }
        if let Some(worker) = self.worker.as_ref() {
            if let Err((rejected_fence, rejected_batch)) = worker.enqueue(ticket, fence, batch) {
                // SAFETY: `rejected_fence` was submitted on `device`; sync unless device lost, then destroy.
                unsafe {
                    if !self.is_device_lost() { let _ = device.wait_for_fences(&[rejected_fence], true, u64::MAX); }
                    device.destroy_fence(rejected_fence, None);
                }
                return Err((classify_vk_present_err(ash_vk::Result::ERROR_DEVICE_LOST, "vkRetirementEnqueue"), rejected_batch));
            }
        } else {
            // SAFETY: synchronous fallback if OS refuses thread creation; wait then destroy `fence`.
            unsafe { let _ = device.wait_for_fences(&[fence], true, u64::MAX); device.destroy_fence(fence, None); }
            drop(batch);
        }
        Ok(())
    }

    pub(super) fn wait_drained(&self) {
        if let Some(w) = self.worker.as_ref() {
            w.wait_drained();
        }
    }

    pub(super) fn mark_device_lost(&self) {
        if let Some(w) = self.worker.as_ref() {
            w.mark_device_lost();
        }
    }

    /// Joins the retirement worker, drops every queued payload, and destroys all pooled `VkFence`s
    /// strictly BEFORE `VulkanDeviceOwner` destroys `VkDevice`.
    pub(super) fn shutdown(&mut self, device: &ash::Device) {
        if let Some(mut w) = self.worker.take() {
            w.shutdown();
        }
        let leftover: Vec<ash_vk::Fence> = {
            let mut pool = self.free_fences.lock().unwrap_or_else(|e| e.into_inner());
            pool.drain(..).collect()
        };
        for f in leftover {
            // SAFETY: worker is joined and `device` is still live.
            unsafe { device.destroy_fence(f, None) };
        }
    }
}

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
    pub(super) context_lost: bool,
}

impl Drop for VulkanWindowState {
    fn drop(&mut self) {
        // SAFETY: Earlier fields of `VulkanNativeSwapchain` already dropped every Skia `Surface`
        // and `DirectContext`, while `VulkanDeviceOwner` (last field) still holds `device` and
        // `instance` alive. When `context_lost` is set, skip `device_wait_idle()` to avoid hanging.
        unsafe {
            if !self.context_lost {
                let _ = self.device.device_wait_idle();
            }
            destroy_sync_objects(&self.device, &mut self.sync_frames);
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
///
/// If an external Skia handle (such as a GPU-backed `Image`) still holds a reference to
/// `GrDirectContext` at swapchain drop, `skip_destroy` is set so the device, instance, and
/// `libvulkan` loader library are intentionally leaked instead of triggering a use-after-free.
pub(super) struct VulkanDeviceOwner {
    pub(super) device: ash::Device,
    pub(super) instance: ash::Instance,
    pub(super) entry: ManuallyDrop<ash::Entry>,
    pub(super) skip_destroy: bool,
    pub(super) context_lost: bool,
    #[cfg(test)]
    pub(super) leaked_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for VulkanDeviceOwner {
    fn drop(&mut self) {
        if self.skip_destroy {
            #[cfg(test)]
            self.leaked_flag
                .store(true, std::sync::atomic::Ordering::Release);
            eprintln!(
                "[nativeview-backend-skia] Vulkan GrDirectContext still has external references at \
                 swapchain drop; leaking VkDevice/VkInstance/libvulkan to prevent use-after-free"
            );
            return;
        }
        // SAFETY: All Skia surfaces, `DirectContext` (verified unique), and child Vulkan objects
        // live in earlier fields of `VulkanNativeSwapchain` and have already been dropped.
        // Skip `device_wait_idle()` when `context_lost` is set so teardown never hangs on a lost GPU.
        unsafe {
            if !self.context_lost {
                let _ = self.device.device_wait_idle();
            }
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
            ManuallyDrop::drop(&mut self.entry);
        }
    }
}

pub(super) struct InstanceGuard {
    instance: ManuallyDrop<ash::Instance>,
    active: bool,
}

impl InstanceGuard {
    pub(super) fn new(instance: ash::Instance) -> Self {
        Self {
            instance: ManuallyDrop::new(instance),
            active: true,
        }
    }

    pub(super) fn get(&self) -> &ash::Instance {
        &self.instance
    }

    pub(super) fn disarm(mut self) -> ash::Instance {
        self.active = false;
        // SAFETY: `self.active` is now `false`, so `Drop` will never touch `self.instance` again,
        // and `disarm` moves out by value.
        unsafe { ManuallyDrop::take(&mut self.instance) }
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if self.active {
            // SAFETY: Partial initialization failed before ownership transfer; child handles
            // dropped first and `self.instance` is destroyed and dropped exactly once here.
            unsafe {
                self.instance.destroy_instance(None);
                ManuallyDrop::drop(&mut self.instance);
            }
        }
    }
}

pub(super) struct SurfaceGuard<'a> {
    loader: &'a ash::khr::surface::Instance,
    surface: ash_vk::SurfaceKHR,
    active: bool,
}

impl<'a> SurfaceGuard<'a> {
    pub(super) fn new(loader: &'a ash::khr::surface::Instance, surface: ash_vk::SurfaceKHR) -> Self {
        Self {
            loader,
            surface,
            active: true,
        }
    }

    pub(super) fn get(&self) -> ash_vk::SurfaceKHR {
        self.surface
    }

    pub(super) fn disarm(mut self) -> ash_vk::SurfaceKHR {
        self.active = false;
        self.surface
    }
}

impl Drop for SurfaceGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            // SAFETY: Partial initialization failed; `self.surface` belongs to `self.loader` and outlives swapchain.
            unsafe { self.loader.destroy_surface(self.surface, None) };
        }
    }
}

pub(super) struct DeviceGuard {
    device: ManuallyDrop<ash::Device>,
    active: bool,
}

impl DeviceGuard {
    pub(super) fn new(device: ash::Device) -> Self {
        Self {
            device: ManuallyDrop::new(device),
            active: true,
        }
    }

    pub(super) fn get(&self) -> &ash::Device {
        &self.device
    }

    pub(super) fn disarm(mut self) -> ash::Device {
        self.active = false;
        // SAFETY: `self.active` is now `false`, so `Drop` will never touch `self.device` again,
        // and `disarm` moves out by value.
        unsafe { ManuallyDrop::take(&mut self.device) }
    }
}

impl Drop for DeviceGuard {
    fn drop(&mut self) {
        if self.active {
            // SAFETY: Partial initialization failed; wait for device idle before destroying
            // `self.device` and dropping the wrapper exactly once here.
            unsafe {
                let _ = self.device.device_wait_idle();
                self.device.destroy_device(None);
                ManuallyDrop::drop(&mut self.device);
            }
        }
    }
}

pub(super) struct SwapchainGuard<'a> {
    loader: &'a ash::khr::swapchain::Device,
    swapchain: ash_vk::SwapchainKHR,
    active: bool,
}

impl<'a> SwapchainGuard<'a> {
    pub(super) fn new(
        loader: &'a ash::khr::swapchain::Device,
        swapchain: ash_vk::SwapchainKHR,
    ) -> Self {
        Self {
            loader,
            swapchain,
            active: true,
        }
    }

    pub(super) fn disarm(mut self) -> ash_vk::SwapchainKHR {
        self.active = false;
        self.swapchain
    }
}

impl Drop for SwapchainGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            // SAFETY: Partial initialization failed; swapchain has no live images wrapped by Skia.
            unsafe { self.loader.destroy_swapchain(self.swapchain, None) };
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
            destroy_sync_objects(self.0, &mut self.1);
            self.1.clear();
        }
    }
}
