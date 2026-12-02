//! Windows Direct3D 12 + DXGI hardware GPU swapchain and offscreen render target
//! (`--features skia-d3d`).
//!
//! Uses `IDXGIFactory4` + `ID3D12Device` + `ID3D12CommandQueue` + `IDXGISwapChain3` +
//! `skia_safe::gpu::d3d::BackendContext` + `direct_contexts::make_d3d` +
//! `backend_render_targets::make_d3d` with `DXGI_SWAP_EFFECT_FLIP_DISCARD`, occlusion probing
//! (`DXGI_STATUS_OCCLUDED` / `DXGI_PRESENT_TEST`), and structured TDR/device-removed handling.

#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
mod setup;

use super::{GpuContextLossReason, GpuSurfaceConfig, GpuSurfaceError, SwapchainExtent};

/// DXGI / Win32 HRESULT codes mapped to structured GPU context-loss reasons.
pub const DXGI_ERROR_DEVICE_REMOVED_RAW: i32 = 0x887A_0005_u32 as i32;
pub const DXGI_ERROR_DEVICE_HUNG_RAW: i32 = 0x887A_0006_u32 as i32;
pub const DXGI_ERROR_DEVICE_RESET_RAW: i32 = 0x887A_0007_u32 as i32;
pub const DXGI_ERROR_DRIVER_INTERNAL_ERROR_RAW: i32 = 0x887A_0020_u32 as i32;
pub const E_OUTOFMEMORY_RAW: i32 = 0x8007_000E_u32 as i32;

/// Classifies a Win32/DXGI `HRESULT` (optionally refined by `ID3D12Device::GetDeviceRemovedReason`)
/// into a [`GpuContextLossReason`] when the D3D12 device is lost.
#[inline]
pub const fn classify_d3d12_hresult_code(
    hr: i32,
    removed_reason: Option<i32>,
) -> Option<GpuContextLossReason> {
    match hr {
        DXGI_ERROR_DEVICE_REMOVED_RAW => match removed_reason {
            Some(DXGI_ERROR_DEVICE_HUNG_RAW) => Some(GpuContextLossReason::DeviceHung),
            Some(DXGI_ERROR_DEVICE_RESET_RAW) => Some(GpuContextLossReason::DeviceReset),
            Some(DXGI_ERROR_DRIVER_INTERNAL_ERROR_RAW) => Some(GpuContextLossReason::DeviceLost),
            Some(E_OUTOFMEMORY_RAW) => Some(GpuContextLossReason::OutOfDeviceMemory),
            _ => Some(GpuContextLossReason::DeviceRemoved),
        },
        DXGI_ERROR_DEVICE_HUNG_RAW => Some(GpuContextLossReason::DeviceHung),
        DXGI_ERROR_DEVICE_RESET_RAW => Some(GpuContextLossReason::DeviceReset),
        DXGI_ERROR_DRIVER_INTERNAL_ERROR_RAW => Some(GpuContextLossReason::DeviceLost),
        E_OUTOFMEMORY_RAW => Some(GpuContextLossReason::OutOfDeviceMemory),
        _ => None,
    }
}

/// Configuration for Direct3D 12 DXGI swapchain creation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct D3D12SwapchainConfig {
    pub extent: SwapchainExtent,
    pub vsync: bool,
    pub buffer_count: u32,
}

impl D3D12SwapchainConfig {
    pub fn from_surface_config(config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
        let extent = config.extent()?;
        Ok(Self {
            extent,
            vsync: config.vsync,
            buffer_count: config.swapchain_image_count.clamp(2, 4),
        })
    }
}

#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
mod imp {
    use raw_window_handle::HasWindowHandle;
    use skia_safe::{
        gpu::{d3d, BackendRenderTarget, DirectContext, FlushInfo, SyncCpu},
        surfaces::BackendSurfaceAccess,
        Surface,
    };
    use windows::{
        core::HRESULT,
        Win32::Graphics::Dxgi::{Common::DXGI_FORMAT_R8G8B8A8_UNORM, IDXGISwapChain3},
    };

    use super::setup::{
        classify_d3d12_hr, create_d3d12_context, create_d3d12_window_resources,
        present_dxgi_swapchain, wrap_dxgi_backbuffers, D3D12FenceTracker,
    };
    use crate::gpu::async_retirement::GpuDropToken;
    use super::D3D12SwapchainConfig;
    use crate::gpu::ganesh::{
        create_ganesh_offscreen_surface, GaneshPresenter, NativeSwapchain,
    };
    use crate::gpu::memory_pressure::trim_direct_context_memory;
    use crate::gpu::{
        GpuBackendKind, GpuContextLossReason, GpuSurfaceConfig, GpuSurfaceError,
        MemoryPressureLevel, SwapchainExtent,
    };

    struct D3D12WindowState {
        // Drop order: Skia surfaces & BackendRenderTargets must drop BEFORE IDXGISwapChain3.
        buffers: Vec<(Surface, BackendRenderTarget)>,
        swap_chain: IDXGISwapChain3,
        buffer_extent: SwapchainExtent,
        active_index: Option<usize>,
        vsync: bool,
        buffer_count: u32,
        occluded: bool,
    }

    enum D3D12Target {
        Window(D3D12WindowState),
        /// Wrapped in `Option` so `Drop` releases it strictly BEFORE `DirectContext` abandon.
        Offscreen { surface: Option<Surface> },
    }

    /// Platform-specific Direct3D 12 swapchain resources managed by [`GaneshPresenter`].
    pub struct D3D12NativeSwapchain {
        // Drop order invariant [INV:gpu-context-loss-drop-order]: surfaces & DirectContext
        // must drop strictly before fence/device/queue/adapter.
        target: D3D12Target,
        fence_tracker: D3D12FenceTracker,
        direct_context: DirectContext,
        _backend_context: d3d::BackendContext,
        context_lost: bool,
        loss_reason: Option<GpuContextLossReason>,
        loss_code: i32,
        loss_detail: Option<String>,
    }

    impl D3D12NativeSwapchain {
        fn new_inner(
            target: D3D12Target,
            fence_tracker: D3D12FenceTracker,
            direct_context: DirectContext,
            backend_context: d3d::BackendContext,
        ) -> Self {
            Self {
                target, fence_tracker, direct_context, _backend_context: backend_context,
                context_lost: false, loss_reason: None, loss_code: 0, loss_detail: None,
            }
        }

        fn record_context_loss(
            &mut self,
            reason: GpuContextLossReason,
            code: i32,
            detail: impl Into<String>,
        ) {
            self.context_lost = true;
            if self.loss_reason.is_none() {
                self.loss_reason = Some(reason);
                self.loss_code = code;
                self.loss_detail = Some(detail.into());
            }
            match &mut self.target {
                D3D12Target::Window(win) => {
                    win.buffers.clear();
                    win.active_index = None;
                }
                D3D12Target::Offscreen { surface } => {
                    surface.take();
                }
            }
            self.fence_tracker.mark_device_lost_and_clear();
            self.direct_context.abandon();
        }

        fn classify_and_record_hr(
            &mut self,
            hr: HRESULT,
            op: &'static str,
            fallback: impl FnOnce() -> GpuSurfaceError,
        ) -> GpuSurfaceError {
            if let Some(err) = classify_d3d12_hr(hr, &self._backend_context.device, op) {
                if let GpuSurfaceError::ContextLost { reason, code, ref detail, .. } = err {
                    self.record_context_loss(reason, code, detail.clone());
                }
                return err;
            }
            if self.direct_context.abandoned() {
                self.record_context_loss(
                    GpuContextLossReason::ContextAbandoned,
                    hr.0,
                    format!("{op}: DirectContext abandoned"),
                );
                return self.context_lost_error();
            }
            fallback()
        }

        fn record_device_removed_hr(&mut self, hr: HRESULT, op: &'static str) -> GpuSurfaceError {
            if let Some(err) = classify_d3d12_hr(hr, &self._backend_context.device, op) {
                if let GpuSurfaceError::ContextLost { reason, code, ref detail, .. } = err {
                    self.record_context_loss(reason, code, detail.clone());
                }
                return err;
            }
            self.record_context_loss(
                GpuContextLossReason::DeviceRemoved,
                hr.0,
                format!("{op}: HRESULT {:#010x}", hr.0),
            );
            self.context_lost_error()
        }

        fn check_device_removed_or_abandoned(&mut self, err: GpuSurfaceError) -> GpuSurfaceError {
            // SAFETY: `device` is a live COM `ID3D12Device`.
            if let Err(removed) = unsafe { self._backend_context.device.GetDeviceRemovedReason() } {
                return self.record_device_removed_hr(
                    removed.code(),
                    "ID3D12Device::GetDeviceRemovedReason",
                );
            }
            if self.direct_context.abandoned() {
                self.record_context_loss(GpuContextLossReason::ContextAbandoned, 0, err.to_string());
                return self.context_lost_error();
            }
            err
        }

        fn sync_cpu_and_clear_retired(&mut self) {
            let flush_ok = self.direct_context.flush_submit_and_sync_cpu().is_ok();
            // SAFETY: `device` is a live COM `ID3D12Device`.
            let dev_ok = unsafe { self._backend_context.device.GetDeviceRemovedReason() }.is_ok();
            if flush_ok && dev_ok && !self.direct_context.abandoned() {
                self.fence_tracker.clear_after_idle();
            } else {
                self.fence_tracker.mark_device_lost_and_clear();
            }
        }

        #[cfg(test)]
        pub(crate) fn direct_context_mut(&mut self) -> &mut DirectContext {
            &mut self.direct_context
        }
    }

    impl Drop for D3D12NativeSwapchain {
        fn drop(&mut self) {
            // SAFETY: `device` is a live COM `ID3D12Device`; `GetDeviceRemovedReason` is safe on lost devices.
            let device_removed =
                unsafe { self._backend_context.device.GetDeviceRemovedReason() }.is_err();
            let lost = self.context_lost || device_removed || self.direct_context.abandoned();
            if !lost {
                let _ = self.direct_context.flush_submit_and_sync_cpu();
            }
            match &mut self.target {
                D3D12Target::Window(win) => {
                    win.buffers.clear();
                    win.active_index = None;
                }
                D3D12Target::Offscreen { surface } => {
                    surface.take();
                }
            }
            if lost {
                self.fence_tracker.mark_device_lost_and_clear();
            }
            self.fence_tracker.shutdown();
            if lost {
                self.direct_context.abandon();
            } else {
                self.direct_context.release_resources_and_abandon();
            }
        }
    }

    /// Real Direct3D 12 hardware GPU swapchain & offscreen render-target presenter.
    pub type D3D12Swapchain = GaneshPresenter<D3D12NativeSwapchain>;

    impl NativeSwapchain for D3D12NativeSwapchain {
        const KIND: GpuBackendKind = GpuBackendKind::Direct3D12;
        const WINDOW_READBACK_ERROR: &'static str =
            "window-attached DXGI swapchain presents directly without CPU readback";

        fn is_window_attached(&self) -> bool {
            matches!(self.target, D3D12Target::Window(_))
        }

        fn is_context_lost(&mut self) -> bool {
            if !self.context_lost {
                // SAFETY: `device` is a live COM `ID3D12Device`.
                if let Err(removed) = unsafe { self._backend_context.device.GetDeviceRemovedReason() }
                {
                    let _ = self.record_device_removed_hr(
                        removed.code(),
                        "ID3D12Device::GetDeviceRemovedReason",
                    );
                } else if self.direct_context.abandoned() {
                    self.record_context_loss(
                        GpuContextLossReason::ContextAbandoned,
                        0,
                        "D3D12 GPU DirectContext abandoned",
                    );
                }
            }
            self.context_lost
        }

        fn context_lost_error(&self) -> GpuSurfaceError {
            GpuSurfaceError::context_lost(
                GpuBackendKind::Direct3D12,
                self.loss_reason.unwrap_or(GpuContextLossReason::ContextAbandoned),
                self.loss_code,
                self.loss_detail
                    .as_deref()
                    .unwrap_or("D3D12 GPU DirectContext lost or abandoned"),
            )
        }

        fn mark_context_lost(&mut self, reason: GpuContextLossReason) {
            self.record_context_loss(reason, 0, format!("D3D12 context marked lost ({reason})"));
        }

        fn trim_gpu_memory(&mut self, level: MemoryPressureLevel) {
            trim_direct_context_memory(&mut self.direct_context, level);
        }

        fn d3d12_device(&self) -> Option<crate::gpu::external_texture_d3d12::D3d12DeviceHandle> {
            Some(crate::gpu::external_texture_d3d12::D3d12DeviceHandle {
                device: self._backend_context.device.clone(),
                queue: self._backend_context.queue.clone(),
            })
        }

        fn current_gpu_ticket(&self) -> u64 {
            self.fence_tracker.current_ticket()
        }

        fn completed_gpu_ticket(&self) -> u64 {
            self.fence_tracker.completed_ticket()
        }

        fn attach_gpu_retirement(&mut self, token: GpuDropToken) -> Option<GpuDropToken> {
            if matches!(self.target, D3D12Target::Window(_)) {
                self.fence_tracker.stage_retired(token);
                None
            } else {
                Some(token)
            }
        }

        fn sync_gpu_before_evict(&mut self) {
            if !self.context_lost && !self.direct_context.abandoned() {
                self.sync_cpu_and_clear_retired();
            } else {
                self.fence_tracker.mark_device_lost_and_clear();
            }
        }

        fn mark_offscreen_synced(&mut self) {
            self.fence_tracker.mark_sync_completed();
        }

        fn offscreen_surface_and_context_mut(
            &mut self,
        ) -> Option<(&mut Surface, &mut DirectContext)> {
            match &mut self.target {
                D3D12Target::Offscreen { surface } => {
                    surface.as_mut().map(|s| (s, &mut self.direct_context))
                }
                D3D12Target::Window(_) => None,
            }
        }

        fn resize_native(&mut self, prev: SwapchainExtent, next: SwapchainExtent) -> Result<bool, GpuSurfaceError> {
            if self.is_context_lost() { return Err(self.context_lost_error()); }
            match &mut self.target {
                D3D12Target::Window(win) => {
                    if next.width == win.buffer_extent.width && next.height == win.buffer_extent.height {
                        win.buffer_extent.scale_factor = next.scale_factor;
                        return Ok(false);
                    }
                    let _ = self.direct_context.flush_submit_and_sync_cpu();
                    win.buffers.clear();
                    win.active_index = None;
                    // SAFETY: All Skia surfaces and COM backbuffer references were flushed and dropped above.
                    let resize_res = unsafe {
                        win.swap_chain.ResizeBuffers(
                            win.buffer_count, next.width, next.height, DXGI_FORMAT_R8G8B8A8_UNORM, Default::default(),
                        )
                    };
                    if let Err(err) = resize_res {
                        if let Some(lost_err) = classify_d3d12_hr(err.code(), &self._backend_context.device, "IDXGISwapChain::ResizeBuffers") {
                            if let GpuSurfaceError::ContextLost { reason, code, ref detail, .. } = lost_err {
                                self.record_context_loss(reason, code, detail.clone());
                            }
                            return Err(lost_err);
                        }
                        if let Ok(restored) = wrap_dxgi_backbuffers(
                            &win.swap_chain, &self._backend_context.device, &mut self.direct_context, win.buffer_extent, win.buffer_count,
                        ) {
                            win.buffers = restored;
                        }
                        let fallback = GpuSurfaceError::SurfaceCreationFailed(format!("IDXGISwapChain::ResizeBuffers failed: {err}"));
                        return Err(self.check_device_removed_or_abandoned(fallback));
                    }
                    win.buffer_extent = next;
                    match wrap_dxgi_backbuffers(
                        &win.swap_chain, &self._backend_context.device, &mut self.direct_context, win.buffer_extent, win.buffer_count,
                    ) {
                        Ok(wrapped) => win.buffers = wrapped,
                        Err(err) => {
                            if let GpuSurfaceError::ContextLost { reason, code, ref detail, .. } = err {
                                self.record_context_loss(reason, code, detail.clone());
                                return Err(err);
                            }
                            let checked = self.check_device_removed_or_abandoned(err);
                            if checked.is_context_lost() { return Err(checked); }
                        }
                    }
                    Ok(true)
                }
                D3D12Target::Offscreen { surface } => {
                    if next.width == prev.width && next.height == prev.height {
                        return Ok(false);
                    }
                    let _ = self.direct_context.flush_submit_and_sync_cpu();
                    let created = match create_ganesh_offscreen_surface(
                        &mut self.direct_context,
                        next,
                        "D3D12",
                    ) {
                        Ok(s) => s,
                        Err(err) => return Err(self.check_device_removed_or_abandoned(err)),
                    };
                    *surface = Some(created);
                    Ok(true)
                }
            }
        }

        fn begin_native_frame(
            &mut self,
            extent: SwapchainExtent,
            _recreations: &mut u64,
        ) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            if let Err(hr) = self.fence_tracker.poll() {
                return Err(self.record_device_removed_hr(hr, "ID3D12Fence::GetCompletedValue"));
            }
            if let D3D12Target::Window(win) = &mut self.target {
                debug_assert_eq!(win.buffer_extent, extent);
                if win.buffers.is_empty() {
                    match wrap_dxgi_backbuffers(
                        &win.swap_chain,
                        &self._backend_context.device,
                        &mut self.direct_context,
                        win.buffer_extent,
                        win.buffer_count,
                    ) {
                        Ok(bufs) => win.buffers = bufs,
                        Err(err) => {
                            if let GpuSurfaceError::ContextLost { reason, code, ref detail, .. } =
                                err
                            {
                                self.record_context_loss(reason, code, detail.clone());
                                return Err(err);
                            }
                            return Err(self.check_device_removed_or_abandoned(err));
                        }
                    }
                }
                // SAFETY: `win.swap_chain` is a valid live `IDXGISwapChain3`.
                let idx = unsafe { win.swap_chain.GetCurrentBackBufferIndex() } as usize;
                if idx >= win.buffers.len() {
                    return Err(GpuSurfaceError::DrawableUnavailable);
                }
                win.active_index = Some(idx);
            }
            Ok(())
        }

        fn active_surface_and_context_mut(
            &mut self,
        ) -> Result<(&mut Surface, &mut DirectContext), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            let s = match &mut self.target {
                D3D12Target::Window(win) => {
                    let idx = win.active_index.ok_or(GpuSurfaceError::DrawableUnavailable)?;
                    win.buffers.get_mut(idx).map(|(surface, _)| surface)
                }
                D3D12Target::Offscreen { surface } => surface.as_mut(),
            }
            .ok_or(GpuSurfaceError::DrawableUnavailable)?;
            Ok((s, &mut self.direct_context))
        }

        fn submit_native_frame(&mut self) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            match &mut self.target {
                D3D12Target::Window(win) => {
                    let idx = win.active_index.ok_or(GpuSurfaceError::DrawableUnavailable)?;
                    let (surface, _) = win
                        .buffers
                        .get_mut(idx)
                        .ok_or(GpuSurfaceError::DrawableUnavailable)?;
                    if let Err(e) = self.direct_context.flush_surface_with_access(
                        surface,
                        BackendSurfaceAccess::Present,
                        &FlushInfo::default(),
                    ) {
                        return Err(self.check_device_removed_or_abandoned(
                            GpuSurfaceError::FlushFailed(e.to_string()),
                        ));
                    }
                    if !self.direct_context.submit(SyncCpu::No) {
                        return Err(self.check_device_removed_or_abandoned(
                            GpuSurfaceError::FlushFailed(
                                "DirectContext::submit returned false".to_string(),
                            ),
                        ));
                    }
                    Ok(())
                }
                D3D12Target::Offscreen { surface } => {
                    let s = surface.as_mut().ok_or(GpuSurfaceError::DrawableUnavailable)?;
                    if let Err(e) = self
                        .direct_context
                        .flush_and_submit_surface(s, SyncCpu::Yes)
                    {
                        return Err(self.check_device_removed_or_abandoned(
                            GpuSurfaceError::FlushFailed(e.to_string()),
                        ));
                    }
                    self.mark_offscreen_synced();
                    Ok(())
                }
            }
        }

        fn present_native_frame(&mut self) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            let hr = if let D3D12Target::Window(win) = &mut self.target {
                win.active_index = None;
                present_dxgi_swapchain(&win.swap_chain, win.vsync, &mut win.occluded)
            } else {
                None
            };
            if let Some(err_hr) = hr {
                let err = self.classify_and_record_hr(err_hr, "IDXGISwapChain::Present", || {
                    GpuSurfaceError::PresentFailed(format!(
                        "IDXGISwapChain::Present failed: HRESULT {:#010x}",
                        err_hr.0
                    ))
                });
                if !err.is_context_lost() {
                    self.sync_cpu_and_clear_retired();
                }
                return Err(err);
            }
            if matches!(self.target, D3D12Target::Window(_))
                && let Err(err) = self.fence_tracker.signal_frame(&self._backend_context.queue)
            {
                let mapped = self.classify_and_record_hr(
                    err.code(),
                    "ID3D12CommandQueue::Signal",
                    || GpuSurfaceError::PresentFailed(format!("ID3D12CommandQueue::Signal failed: {err}")),
                );
                if !mapped.is_context_lost() {
                    self.sync_cpu_and_clear_retired();
                }
                return Err(mapped);
            }
            Ok(())
        }

        fn abort_native_frame(&mut self) {
            if let D3D12Target::Window(win) = &mut self.target {
                win.active_index = None;
            }
        }
    }

    impl D3D12Swapchain {
        /// Creates an offscreen D3D12 hardware GPU context and VRAM-backed Skia render target.
        pub fn new_offscreen(config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
            let d3d_cfg = D3D12SwapchainConfig::from_surface_config(config)?;
            let (_factory, backend_context, mut direct_context) = create_d3d12_context()?;
            let surface = match create_ganesh_offscreen_surface(
                &mut direct_context,
                d3d_cfg.extent,
                "D3D12",
            ) {
                Ok(s) => s,
                Err(err) => {
                    direct_context.release_resources_and_abandon();
                    return Err(err);
                }
            };
            let fence_tracker = match D3D12FenceTracker::new(&backend_context.device) {
                Ok(ft) => ft,
                Err(err) => {
                    drop(surface);
                    direct_context.release_resources_and_abandon();
                    return Err(err);
                }
            };
            Ok(Self::new(
                D3D12NativeSwapchain::new_inner(
                    D3D12Target::Offscreen { surface: Some(surface) },
                    fence_tracker, direct_context, backend_context,
                ),
                d3d_cfg.extent,
            ))
        }

        /// Attaches a DXGI `IDXGISwapChain3` directly to a Win32 `HWND` window handle.
        pub fn from_window<W: HasWindowHandle>(
            window: &W, config: GpuSurfaceConfig,
        ) -> Result<Self, GpuSurfaceError> {
            let d3d_cfg = D3D12SwapchainConfig::from_surface_config(config)?;
            let raw = window
                .window_handle()
                .map_err(|e| GpuSurfaceError::WindowHandleError(e.to_string()))?
                .as_raw();
            let (backend_context, mut direct_context, swap_chain, mut buffers) =
                create_d3d12_window_resources(raw, d3d_cfg)?;
            let fence_tracker = match D3D12FenceTracker::new(&backend_context.device) {
                Ok(ft) => ft,
                Err(err) => {
                    buffers.clear();
                    direct_context.release_resources_and_abandon();
                    drop(direct_context);
                    drop(swap_chain);
                    return Err(err);
                }
            };
            Ok(Self::new(
                D3D12NativeSwapchain::new_inner(
                    D3D12Target::Window(D3D12WindowState {
                        swap_chain, buffers, buffer_extent: d3d_cfg.extent, active_index: None,
                        vsync: d3d_cfg.vsync, buffer_count: d3d_cfg.buffer_count, occluded: false,
                    }),
                    fence_tracker, direct_context, backend_context,
                ),
                d3d_cfg.extent,
            ))
        }
    }
}

#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
pub use imp::{D3D12NativeSwapchain, D3D12Swapchain};
