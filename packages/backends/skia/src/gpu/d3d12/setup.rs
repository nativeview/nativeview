//! Direct3D 12 device/adapter/swapchain initialization, backbuffer wrapping, and HRESULT
//! classification helpers (`--features skia-d3d` on Windows).

use std::ffi::c_void;

use raw_window_handle::RawWindowHandle;
use skia_safe::{
    gpu::{
        backend_render_targets, d3d, direct_contexts, surfaces, BackendRenderTarget, DirectContext,
        Protected, SurfaceOrigin,
    },
    ColorType, Surface,
};
use windows::{
    core::{Interface, HRESULT},
    Win32::{
        Foundation::{DXGI_STATUS_OCCLUDED, HWND},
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
    },
};

use super::{classify_d3d12_hresult_code, D3D12SwapchainConfig};
use crate::gpu::{GpuBackendKind, GpuSurfaceError, SwapchainExtent};

pub(super) type GpuDropToken = Box<dyn std::any::Any + Send>;

/// Monotonic `ID3D12Fence` ticket tracker + deferred retirement queue for external textures.
pub(super) struct D3D12FenceTracker {
    // Drop order: retired payloads drop strictly BEFORE `fence`.
    retired: Vec<(u64, GpuDropToken)>,
    staged: Vec<GpuDropToken>,
    fence: ID3D12Fence,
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
            retired: Vec::new(),
            staged: Vec::new(),
            fence,
            next_ticket: 1,
            completed_ticket: 0,
        })
    }

    #[inline]
    pub(super) fn current_ticket(&self) -> u64 {
        self.next_ticket
    }

    #[inline]
    pub(super) fn completed_ticket(&self) -> u64 {
        self.completed_ticket
    }

    pub(super) fn stage_retired(&mut self, token: GpuDropToken) {
        self.staged.push(token);
    }

    pub(super) fn poll(&mut self) -> u64 {
        // SAFETY: `self.fence` is a live COM `ID3D12Fence`.
        let val = unsafe { self.fence.GetCompletedValue() };
        if val != u64::MAX {
            self.completed_ticket = self.completed_ticket.max(val);
            let done = self.completed_ticket;
            self.retired.retain(|(ticket, _)| *ticket > done);
        }
        self.completed_ticket
    }

    pub(super) fn signal_frame(&mut self, queue: &ID3D12CommandQueue) -> windows::core::Result<()> {
        let ticket = self.next_ticket;
        self.next_ticket = ticket.saturating_add(1);
        // SAFETY: `queue` and `self.fence` belong to the same live `ID3D12Device`.
        unsafe { queue.Signal(&self.fence, ticket) }?;
        for tok in self.staged.drain(..) {
            self.retired.push((ticket, tok));
        }
        let _ = self.poll();
        Ok(())
    }

    pub(super) fn mark_sync_completed(&mut self) {
        self.completed_ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.saturating_add(1);
        self.staged.clear();
        self.retired.clear();
    }

    pub(super) fn clear(&mut self) {
        self.staged.clear();
        self.retired.clear();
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
    // SAFETY: `backend_context` holds live D3D12 COM interfaces kept alive inside `D3D12NativeSwapchain` longer than `DirectContext`.
    let direct_context =
        unsafe { direct_contexts::make_d3d(&backend_context, None) }.ok_or_else(|| {
            GpuSurfaceError::SurfaceCreationFailed(
                "skia_safe::gpu::direct_contexts::make_d3d returned None".to_string(),
            )
        })?;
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
            // SAFETY: `device` is a live COM `ID3D12Device`.
            if err.is_context_lost()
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
