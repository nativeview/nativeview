//! Direct3D 12 device/adapter/swapchain initialization, backbuffer wrapping, and HRESULT
//! classification helpers (`--features skia-d3d` on Windows).

use std::ffi::c_void;
use std::sync::Arc;

use raw_window_handle::RawWindowHandle;
use skia_safe::{
    gpu::{
        backend_render_targets, d3d, direct_contexts, surfaces, BackendRenderTarget, DirectContext,
        Protected, SurfaceOrigin,
    },
    ColorType, Surface,
};
use windows::{
    core::{Interface, HRESULT, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, DXGI_STATUS_OCCLUDED, HANDLE, HWND},
        Graphics::{
            Direct3D::D3D_FEATURE_LEVEL_11_0,
            Direct3D12::{
                D3D12CreateDevice, ID3D12CommandQueue, ID3D12Device, ID3D12Fence,
                D3D12_FENCE_FLAG_NONE, D3D12_RESOURCE_STATE_COMMON,
            },
            Dxgi::{
                Common::{
                    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
                    DXGI_STANDARD_MULTISAMPLE_QUALITY_PATTERN,
                },
                CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4, IDXGISwapChain3,
                DXGI_ADAPTER_FLAG, DXGI_ADAPTER_FLAG_NONE, DXGI_ADAPTER_FLAG_SOFTWARE,
                DXGI_ERROR_DEVICE_REMOVED, DXGI_PRESENT, DXGI_PRESENT_TEST,
                DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD,
                DXGI_USAGE_RENDER_TARGET_OUTPUT,
            },
        },
        System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE},
    },
};

use super::{classify_d3d12_hresult_code, D3D12SwapchainConfig};
use crate::gpu::async_retirement::{
    AsyncRetirementWorker, FenceWaitDriver, FenceWaitOutcome, GpuDropToken,
};
use crate::gpu::{GpuBackendKind, GpuSurfaceError, SwapchainExtent};

/// RAII Win32 auto-reset event handle shared by the D3D12 retirement worker and its shutdown waker.
struct Win32Event(HANDLE);

// SAFETY: Win32 `HANDLE` events are kernel objects safe to signal (`SetEvent`) and wait on
// (`WaitForSingleObject`) across threads; `CloseHandle` runs only when the last `Arc` drops.
unsafe impl Send for Win32Event {}
// SAFETY: same kernel handle synchronization guarantee as `Send` above.
unsafe impl Sync for Win32Event {}

impl Win32Event {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: creating an unnamed auto-reset event with no security descriptor is valid.
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }?;
        Ok(Self(handle))
    }

    fn signal(&self) {
        // SAFETY: `self.0` is a live Win32 event handle owned by this `Arc`.
        unsafe {
            let _ = SetEvent(self.0);
        }
    }
}

impl Drop for Win32Event {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: last `Arc<Win32Event>` reference dropped after worker join.
            unsafe {
                let _ = CloseHandle(self.0);
            }
            self.0 = HANDLE::default();
        }
    }
}

struct D3D12FenceDriver {
    fence: ID3D12Fence,
    event: Arc<Win32Event>,
}

impl FenceWaitDriver for D3D12FenceDriver {
    type Fence = ();

    fn wait_fence(&mut self, ticket: u64, _fence: &()) -> FenceWaitOutcome {
        // SAFETY: `self.fence` is a live COM `ID3D12Fence` retained by this driver.
        let done = unsafe { self.fence.GetCompletedValue() };
        if done == u64::MAX {
            return FenceWaitOutcome::DeviceLost;
        }
        if done >= ticket {
            return FenceWaitOutcome::Completed(done);
        }
        // SAFETY: `self.fence` and `self.event.0` are live; `SetEvent` wakes shutdown cleanly.
        if unsafe { self.fence.SetEventOnCompletion(ticket, self.event.0) }.is_err() {
            return FenceWaitOutcome::DeviceLost;
        }
        // SAFETY: `self.event.0` is a valid live Win32 event handle.
        unsafe {
            let _ = WaitForSingleObject(self.event.0, INFINITE);
        }
        // SAFETY: re-read completed value to distinguish GPU completion from shutdown wake.
        let after = unsafe { self.fence.GetCompletedValue() };
        if after == u64::MAX {
            FenceWaitOutcome::DeviceLost
        } else if after >= ticket {
            FenceWaitOutcome::Completed(after)
        } else {
            FenceWaitOutcome::Pending
        }
    }
}

/// Monotonic `ID3D12Fence` ticket tracker + push-based async retirement worker for external textures.
pub(super) struct D3D12FenceTracker {
    // Drop order: `staged` & `worker` (joins thread, drops retired payloads) strictly BEFORE `fence`,
    // and `fence` strictly BEFORE `_event` (`CloseHandle` never runs while `ID3D12Fence` is alive).
    staged: Vec<GpuDropToken>,
    worker: Option<AsyncRetirementWorker<()>>,
    fence: ID3D12Fence,
    _event: Option<Arc<Win32Event>>,
    next_ticket: u64,
    completed_ticket: u64,
}

impl D3D12FenceTracker {
    pub(super) fn new(device: &ID3D12Device) -> Result<Self, GpuSurfaceError> {
        // SAFETY: `device` is a live COM `ID3D12Device`.
        let fence: ID3D12Fence =
            unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.map_err(|e| {
                GpuSurfaceError::SurfaceCreationFailed(format!("ID3D12Device::CreateFence failed: {e}"))
            })?;
        Ok(Self {
            staged: Vec::new(),
            worker: None,
            fence,
            _event: None,
            next_ticket: 1,
            completed_ticket: 0,
        })
    }

    fn ensure_worker(&mut self) -> Option<&AsyncRetirementWorker<()>> {
        if self.worker.is_none() {
            let event = match self._event.as_ref() {
                Some(ev) => Arc::clone(ev),
                None => {
                    let ev = Arc::new(Win32Event::new().ok()?);
                    self._event = Some(Arc::clone(&ev));
                    ev
                }
            };
            let wake_evt = Arc::clone(&event);
            self.worker = AsyncRetirementWorker::spawn(
                "nv-d3d12-retire",
                D3D12FenceDriver {
                    fence: self.fence.clone(),
                    event,
                },
                Some(Box::new(move || wake_evt.signal())),
            );
        }
        self.worker.as_ref()
    }

    #[inline]
    pub(super) fn current_ticket(&self) -> u64 {
        self.next_ticket
    }

    #[inline]
    pub(super) fn completed_ticket(&self) -> u64 {
        let async_done = self.worker.as_ref().map_or(0, AsyncRetirementWorker::completed_ticket);
        self.completed_ticket.max(async_done)
    }

    pub(super) fn stage_retired(&mut self, token: GpuDropToken) {
        self.staged.push(token);
    }

    /// Reads `ID3D12Fence::GetCompletedValue()`; returns `Err(DXGI_ERROR_DEVICE_REMOVED)` when
    /// `u64::MAX` or worker device loss is observed so callers propagate context loss immediately.
    pub(super) fn poll(&mut self) -> Result<u64, HRESULT> {
        if self.worker.as_ref().is_some_and(AsyncRetirementWorker::is_device_lost) {
            return Err(DXGI_ERROR_DEVICE_REMOVED);
        }
        // SAFETY: `self.fence` is a live COM `ID3D12Fence`.
        let val = unsafe { self.fence.GetCompletedValue() };
        if val == u64::MAX {
            return Err(DXGI_ERROR_DEVICE_REMOVED);
        }
        self.completed_ticket = self.completed_ticket.max(val);
        if let Some(w) = self.worker.as_ref() {
            w.advance_completed_ticket(val);
        }
        Ok(self.completed_ticket())
    }

    pub(super) fn signal_frame(&mut self, queue: &ID3D12CommandQueue) -> windows::core::Result<()> {
        let ticket = self.next_ticket;
        // SAFETY: `queue` and `self.fence` belong to the same live `ID3D12Device`.
        // Increment `next_ticket` strictly AFTER `queue.Signal` succeeds so failures never desync.
        unsafe { queue.Signal(&self.fence, ticket) }?;
        self.next_ticket = ticket.saturating_add(1);
        let batch = std::mem::take(&mut self.staged);
        if !batch.is_empty() {
            if let Some(worker) = self.ensure_worker() {
                if let Err((_, rejected)) = worker.enqueue(ticket, (), batch) {
                    drop(rejected);
                }
            } else if let Ok(ev) = Win32Event::new() {
                // SAFETY: `self.fence` and `ev.0` are live; synchronous fallback if thread spawn fails.
                if unsafe { self.fence.SetEventOnCompletion(ticket, ev.0) }.is_ok() {
                    // SAFETY: `ev.0` is a valid live Win32 event handle.
                    unsafe {
                        let _ = WaitForSingleObject(ev.0, INFINITE);
                    }
                }
                drop(batch);
            }
        }
        let _ = self.poll();
        Ok(())
    }

    pub(super) fn mark_sync_completed(&mut self) {
        self.completed_ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.saturating_add(1);
        self.staged.clear();
        if let Some(w) = self.worker.as_ref() {
            w.advance_completed_ticket(self.completed_ticket);
            w.wait_drained();
        }
    }

    pub(super) fn clear_after_idle(&mut self) {
        self.staged.clear();
        if let Some(w) = self.worker.as_ref() {
            w.wait_drained();
        }
    }

    pub(super) fn mark_device_lost_and_clear(&mut self) {
        self.staged.clear();
        if let Some(w) = self.worker.as_ref() {
            w.mark_device_lost();
        }
    }

    pub(super) fn shutdown(&mut self) {
        self.staged.clear();
        if let Some(mut w) = self.worker.take() {
            w.shutdown();
        }
    }
}

impl Drop for D3D12FenceTracker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub(super) fn present_dxgi_swapchain(
    swap_chain: &IDXGISwapChain3,
    vsync: bool,
    occluded: &mut bool,
) -> Option<HRESULT> {
    let sync_interval = u32::from(vsync);
    if *occluded {
        // SAFETY: `swap_chain` is live; probe occlusion with `DXGI_PRESENT_TEST`.
        let test_hr = unsafe { swap_chain.Present(0, DXGI_PRESENT_TEST) };
        if test_hr == DXGI_STATUS_OCCLUDED {
            return None;
        }
        if test_hr.is_err() {
            return Some(test_hr);
        }
        *occluded = false;
    }
    // SAFETY: `swap_chain` is live and active backbuffer was flushed in `submit_native_frame`.
    let live_hr = unsafe { swap_chain.Present(sync_interval, DXGI_PRESENT::default()) };
    if live_hr == DXGI_STATUS_OCCLUDED {
        *occluded = true;
        return None;
    }
    live_hr.is_err().then_some(live_hr)
}

pub(super) type D3D12WindowResources = (
    d3d::BackendContext,
    DirectContext,
    IDXGISwapChain3,
    Vec<(Surface, BackendRenderTarget)>,
);

pub(super) fn classify_d3d12_hr(
    hr: HRESULT,
    device: &ID3D12Device,
    op: &'static str,
) -> Option<GpuSurfaceError> {
    let removed_code = if hr == DXGI_ERROR_DEVICE_REMOVED {
        // SAFETY: `device` is a live COM `ID3D12Device`; `GetDeviceRemovedReason` is safe on lost devices.
        unsafe { device.GetDeviceRemovedReason() }.err().map(|e| e.code().0)
    } else {
        None
    };
    let reason = classify_d3d12_hresult_code(hr.0, removed_code)?;
    let code = removed_code.unwrap_or(hr.0);
    Some(GpuSurfaceError::context_lost(
        GpuBackendKind::Direct3D12,
        reason,
        code,
        format!("{op}: HRESULT {code:#010x}"),
    ))
}

pub(super) fn create_d3d12_context(
) -> Result<(IDXGIFactory4, d3d::BackendContext, DirectContext), GpuSurfaceError> {
    // SAFETY: `CreateDXGIFactory1` has no memory preconditions and returns an owned COM pointer.
    let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory1() }.map_err(|e| {
        GpuSurfaceError::DeviceUnavailable(format!("CreateDXGIFactory1 failed: {e}"))
    })?;
    let (adapter, device) = pick_hardware_adapter(&factory)?;
    // SAFETY: `device` is a live `ID3D12Device` and `Default::default()` initializes a valid direct queue desc.
    let queue: ID3D12CommandQueue = unsafe { device.CreateCommandQueue(&Default::default()) }
        .map_err(|e| {
            GpuSurfaceError::DeviceUnavailable(format!("CreateCommandQueue failed: {e}"))
        })?;
    let backend_context = d3d::BackendContext {
        adapter,
        device,
        queue,
        memory_allocator: None,
        protected_context: Protected::No,
    };
    let opts = crate::gpu::pso::tuned_context_options();
    // SAFETY: `backend_context` holds live D3D12 COM interfaces kept alive inside `D3D12NativeSwapchain` longer than `DirectContext`.
    let mut direct_context =
        unsafe { direct_contexts::make_d3d(&backend_context, &opts) }.ok_or_else(|| {
            GpuSurfaceError::SurfaceCreationFailed(
                "skia_safe::gpu::direct_contexts::make_d3d returned None".to_string(),
            )
        })?;
    crate::gpu::pso::maybe_warmup_ui_pipelines(&mut direct_context);
    Ok((factory, backend_context, direct_context))
}

fn pick_hardware_adapter(
    factory: &IDXGIFactory4,
) -> Result<(IDXGIAdapter1, ID3D12Device), GpuSurfaceError> {
    for idx in 0.. {
        // SAFETY: `factory` is a valid live `IDXGIFactory4`; DXGI signals end of list via `Err`.
        let adapter = match unsafe { factory.EnumAdapters1(idx) } {
            Ok(a) => a,
            Err(_) => break,
        };
        // SAFETY: `adapter` is a valid live `IDXGIAdapter1`.
        let desc = match unsafe { adapter.GetDesc1() } {
            Ok(d) => d,
            Err(_) => continue,
        };
        if (DXGI_ADAPTER_FLAG(desc.Flags as _) & DXGI_ADAPTER_FLAG_SOFTWARE)
            != DXGI_ADAPTER_FLAG_NONE
        {
            continue;
        }
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: `adapter` is a valid live `IDXGIAdapter1` and `&mut device` is a valid COM out-parameter.
        if unsafe { D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device) }.is_ok()
            && let Some(dev) = device
        {
            return Ok((adapter, dev));
        }
    }
    Err(GpuSurfaceError::DeviceUnavailable(
        "no hardware Direct3D 12 adapter available".to_string(),
    ))
}

pub(super) fn wrap_dxgi_backbuffers(
    swap_chain: &IDXGISwapChain3,
    device: &ID3D12Device,
    direct_context: &mut DirectContext,
    extent: SwapchainExtent,
    buffer_count: u32,
) -> Result<Vec<(Surface, BackendRenderTarget)>, GpuSurfaceError> {
    let mut out = Vec::with_capacity(buffer_count as usize);
    for i in 0..buffer_count {
        // SAFETY: `swap_chain` is live and `i < buffer_count` indexes an allocated swapchain backbuffer.
        let resource = unsafe { swap_chain.GetBuffer(i) }.map_err(|e| {
            classify_d3d12_hr(e.code(), device, "IDXGISwapChain::GetBuffer").unwrap_or_else(|| {
                GpuSurfaceError::SurfaceCreationFailed(format!("GetBuffer({i}) failed: {e}"))
            })
        })?;
        let backend_rt = backend_render_targets::make_d3d(
            (extent.width as i32, extent.height as i32),
            &d3d::TextureResourceInfo {
                resource,
                alloc: None,
                resource_state: D3D12_RESOURCE_STATE_COMMON,
                format: DXGI_FORMAT_R8G8B8A8_UNORM,
                sample_count: 1,
                level_count: 0,
                sample_quality_pattern: DXGI_STANDARD_MULTISAMPLE_QUALITY_PATTERN,
                protected: Protected::No,
            },
        );
        let surface = surfaces::wrap_backend_render_target(
            direct_context,
            &backend_rt,
            SurfaceOrigin::TopLeft,
            ColorType::RGBA8888,
            None,
            None,
        )
        .ok_or_else(|| {
            GpuSurfaceError::SurfaceCreationFailed(format!(
                "wrap_backend_render_target returned None for DXGI buffer {i}"
            ))
        })?;
        out.push((surface, backend_rt));
    }
    Ok(out)
}

pub(super) fn create_d3d12_window_resources(
    raw: RawWindowHandle,
    d3d_cfg: D3D12SwapchainConfig,
) -> Result<D3D12WindowResources, GpuSurfaceError> {
    let hwnd = match raw {
        RawWindowHandle::Win32(win32) => HWND(win32.hwnd.get() as *mut c_void),
        other => {
            return Err(GpuSurfaceError::WindowHandleError(format!(
                "unsupported RawWindowHandle for Direct3D 12: {other:?}"
            )));
        }
    };
    let (factory, backend_context, mut direct_context) = create_d3d12_context()?;
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: d3d_cfg.extent.width,
        Height: d3d_cfg.extent.height,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: d3d_cfg.buffer_count,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    // SAFETY: `factory`, `backend_context.queue`, and `hwnd` are valid live handles.
    let swap_chain: IDXGISwapChain3 = match unsafe {
        factory.CreateSwapChainForHwnd(&backend_context.queue, hwnd, &desc, None, None)
    }
    .map_err(|e| {
        GpuSurfaceError::SurfaceCreationFailed(format!("CreateSwapChainForHwnd failed: {e}"))
    })
    .and_then(|sc| {
        sc.cast().map_err(|e| {
            GpuSurfaceError::SurfaceCreationFailed(format!("cast IDXGISwapChain3 failed: {e}"))
        })
    }) {
        Ok(sc) => sc,
        Err(err) => {
            // SAFETY: `device` is a live COM `ID3D12Device`.
            if unsafe { backend_context.device.GetDeviceRemovedReason() }.is_err()
                || direct_context.abandoned()
            {
                direct_context.abandon();
            } else {
                direct_context.release_resources_and_abandon();
            }
            return Err(err);
        }
    };
    let buffers = match wrap_dxgi_backbuffers(
        &swap_chain,
        &backend_context.device,
        &mut direct_context,
        d3d_cfg.extent,
        d3d_cfg.buffer_count,
    ) {
        Ok(bufs) => bufs,
        Err(err) => {
            if err.is_context_lost()
                // SAFETY: `device` is a live COM `ID3D12Device`.
                || unsafe { backend_context.device.GetDeviceRemovedReason() }.is_err()
                || direct_context.abandoned()
            {
                direct_context.abandon();
            } else {
                let _ = direct_context.flush_submit_and_sync_cpu();
                direct_context.release_resources_and_abandon();
            }
            drop(direct_context);
            drop(swap_chain);
            return Err(err);
        }
    };
    Ok((backend_context, direct_context, swap_chain, buffers))
}
