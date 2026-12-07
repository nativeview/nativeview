//! Unit tests for GPU context-loss error classification, memory-pressure enum round-trips, and
//! live raw `DirectContext::abandon()` detection + pixel-identical teardown/rebuild.

use super::d3d12::{
    classify_d3d12_hresult_code, DXGI_ERROR_DEVICE_HUNG_RAW, DXGI_ERROR_DEVICE_REMOVED_RAW,
    DXGI_ERROR_DEVICE_RESET_RAW, DXGI_ERROR_DRIVER_INTERNAL_ERROR_RAW, E_OUTOFMEMORY_RAW,
};
use super::metal::classify_metal_cmd_error_code;
use super::vulkan::classify_vk_raw_error;
use super::{
    GpuBackendKind, GpuContextLossReason, GpuSurfaceError, MemoryPressureLevel,
};

#[test]
fn memory_pressure_level_repr_roundtrip() {
    assert_eq!(MemoryPressureLevel::try_from_u8(1), Some(MemoryPressureLevel::Moderate));
    assert_eq!(MemoryPressureLevel::try_from_u8(2), Some(MemoryPressureLevel::Background));
    assert_eq!(MemoryPressureLevel::try_from_u8(3), Some(MemoryPressureLevel::Critical));
    assert_eq!(MemoryPressureLevel::try_from_u8(0), None);
    assert_eq!(MemoryPressureLevel::try_from_u8(4), None);
}

#[test]
fn gpu_surface_error_context_loss_helpers() {
    let err = GpuSurfaceError::context_lost(
        GpuBackendKind::Metal,
        GpuContextLossReason::DeviceRemoved,
        11,
        "eGPU unplugged",
    );
    assert!(err.is_context_lost());
    assert_eq!(err.context_loss_reason(), Some(GpuContextLossReason::DeviceRemoved));
    assert!(err.to_string().contains("eGPU unplugged"));

    let non_fatal = GpuSurfaceError::SwapchainOutOfDate("resized".into());
    assert!(!non_fatal.is_context_lost());
    assert_eq!(non_fatal.context_loss_reason(), None);
}

#[test]
fn native_error_classifiers_map_fatal_and_non_fatal_codes() {
    // Metal `MTLCommandBufferError` codes
    assert_eq!(classify_metal_cmd_error_code(11), GpuContextLossReason::DeviceRemoved);
    assert_eq!(classify_metal_cmd_error_code(2), GpuContextLossReason::DeviceHung);
    assert_eq!(classify_metal_cmd_error_code(8), GpuContextLossReason::OutOfDeviceMemory);
    assert_eq!(classify_metal_cmd_error_code(99), GpuContextLossReason::DeviceLost);

    // Vulkan `VkResult` raw integer codes
    assert_eq!(classify_vk_raw_error(-4), Some(GpuContextLossReason::DeviceLost));
    assert_eq!(classify_vk_raw_error(-1_000_000_000), Some(GpuContextLossReason::SurfaceLost));
    assert_eq!(classify_vk_raw_error(-2), Some(GpuContextLossReason::OutOfDeviceMemory));
    assert_eq!(classify_vk_raw_error(-1_000_001_004), None); // ERROR_OUT_OF_DATE_KHR is recoverable
    assert_eq!(classify_vk_raw_error(1_000_001_003), None);  // SUBOPTIMAL_KHR is non-fatal
    assert_eq!(classify_vk_raw_error(0), None);              // SUCCESS

    // Direct3D 12 / DXGI `HRESULT` codes with `GetDeviceRemovedReason` refinement
    assert_eq!(
        classify_d3d12_hresult_code(DXGI_ERROR_DEVICE_REMOVED_RAW, None),
        Some(GpuContextLossReason::DeviceRemoved)
    );
    assert_eq!(
        classify_d3d12_hresult_code(DXGI_ERROR_DEVICE_REMOVED_RAW, Some(DXGI_ERROR_DEVICE_HUNG_RAW)),
        Some(GpuContextLossReason::DeviceHung)
    );
    assert_eq!(
        classify_d3d12_hresult_code(DXGI_ERROR_DEVICE_REMOVED_RAW, Some(DXGI_ERROR_DEVICE_RESET_RAW)),
        Some(GpuContextLossReason::DeviceReset)
    );
    assert_eq!(
        classify_d3d12_hresult_code(DXGI_ERROR_DEVICE_REMOVED_RAW, Some(E_OUTOFMEMORY_RAW)),
        Some(GpuContextLossReason::OutOfDeviceMemory)
    );
    assert_eq!(
        classify_d3d12_hresult_code(DXGI_ERROR_DEVICE_HUNG_RAW, None),
        Some(GpuContextLossReason::DeviceHung)
    );
    assert_eq!(
        classify_d3d12_hresult_code(DXGI_ERROR_DEVICE_RESET_RAW, None),
        Some(GpuContextLossReason::DeviceReset)
    );
    assert_eq!(
        classify_d3d12_hresult_code(DXGI_ERROR_DRIVER_INTERNAL_ERROR_RAW, None),
        Some(GpuContextLossReason::DeviceLost)
    );
    assert_eq!(classify_d3d12_hresult_code(0, None), None);
    assert_eq!(classify_d3d12_hresult_code(0x087A_0001_u32 as i32, None), None); // DXGI_STATUS_OCCLUDED
}

#[cfg(any(
    all(feature = "skia-metal", target_os = "macos"),
    feature = "skia-vulkan",
    all(feature = "skia-d3d", target_os = "windows")
))]
fn sample_context_loss_scene() -> crate::DisplayList {
    use nativeview_abi::ColorRgba;
    use nativeview_engine::LayoutRect;
    use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient};

    crate::DisplayList {
        ops: vec![
            crate::PaintOp::DrawShadow {
                rect: LayoutRect { x: 10.0, y: 10.0, width: 120.0, height: 64.0 },
                radius: 10.0,
                offset_x: 2.0,
                offset_y: 4.0,
                blur_radius: 8.0,
                spread_radius: 0.0,
                color: ColorRgba::rgba(0, 0, 0, 150),
                border_width: 0.0,
                inset: false,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            crate::PaintOp::FillRoundedRectGradient {
                rect: LayoutRect { x: 10.0, y: 10.0, width: 120.0, height: 64.0 },
                radius: 10.0,
                gradient: BackgroundFill::Linear(LinearGradient::new(
                    45.0,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgb(37, 99, 235)),
                        GradientStop::new(1.0, ColorRgba::rgb(16, 185, 129)),
                    ],
                )),
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            crate::PaintOp::DrawText {
                rect: LayoutRect { x: 14.0, y: 84.0, width: 140.0, height: 24.0 },
                text: "GPU recovery check".to_owned(),
                font_size: 13.0,
                font_weight: 500,
                text_align: crate::text::TextAlign::Left,
                color: ColorRgba::WHITE,
            },
        ],
    }
}

#[cfg(all(feature = "skia-metal", target_os = "macos"))]
#[test]
fn metal_live_direct_context_abandon_guards_all_entries_and_recovers_bit_identical() {
    use nativeview_abi::ColorRgba;

    use super::metal::MetalSwapchain;
    use super::{GpuFramePresenter, GpuSurfaceConfig};
    use crate::PixelBuffer;

    let cfg = GpuSurfaceConfig {
        width: 160,
        height: 120,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    let dl = sample_context_loss_scene();
    let clear = ColorRgba::rgb(15, 23, 42);

    let mut sw = MetalSwapchain::new_offscreen(cfg).expect("live Metal offscreen swapchain");
    assert!(!sw.is_context_lost());
    sw.begin_frame().expect("begin baseline");
    sw.render_display_list(&dl, 1.0, clear, None)
        .expect("render baseline");
    sw.submit_frame().expect("submit baseline");
    sw.present_frame().expect("present baseline");
    let mut baseline = PixelBuffer::new(160, 120);
    sw.copy_to_pixel_buffer(&mut baseline)
        .expect("readback baseline");

    // Memory-pressure trims keep the live context healthy and rendering identically.
    for level in [
        MemoryPressureLevel::Moderate,
        MemoryPressureLevel::Background,
        MemoryPressureLevel::Critical,
    ] {
        sw.trim_gpu_memory(level);
    }
    assert!(!sw.is_context_lost());

    // Simulate driver-level Skia Ganesh abandonment directly on the live Metal DirectContext.
    sw.inner_mut().direct_context_mut().abandon();
    assert!(
        sw.is_context_lost(),
        "MetalSwapchain must detect raw DirectContext::abandon()"
    );
    assert!(
        sw.begin_frame().is_err_and(|e| e.is_context_lost()),
        "begin_frame must refuse abandoned Metal context with ContextLost"
    );
    assert!(
        sw.resize(160, 120, 1.0).is_err_and(|e| e.is_context_lost()),
        "resize must refuse abandoned Metal context with ContextLost"
    );
    assert!(
        sw.render_cached_with_plugins(&dl, 1.0, clear, None)
            .is_err_and(|e| e.is_context_lost()),
        "render_cached_with_plugins must refuse abandoned Metal context with ContextLost"
    );
    let mut scratch = PixelBuffer::new(160, 120);
    assert!(
        sw.copy_to_pixel_buffer(&mut scratch)
            .is_err_and(|e| e.is_context_lost()),
        "copy_to_pixel_buffer must refuse abandoned Metal context with ContextLost"
    );

    // Safe eviction & teardown must never hang or UAF.
    sw.evict_and_abandon_for_loss(GpuContextLossReason::ContextAbandoned);
    drop(sw);

    // Fresh Metal swapchain rebuild must produce bit-identical pixels.
    let mut rebuilt = MetalSwapchain::new_offscreen(cfg).expect("rebuild Metal swapchain");
    assert!(!rebuilt.is_context_lost());
    rebuilt.begin_frame().expect("begin rebuilt");
    rebuilt
        .render_display_list(&dl, 1.0, clear, None)
        .expect("render rebuilt");
    rebuilt.submit_frame().expect("submit rebuilt");
    rebuilt.present_frame().expect("present rebuilt");
    let mut recovered = PixelBuffer::new(160, 120);
    rebuilt
        .copy_to_pixel_buffer(&mut recovered)
        .expect("readback recovered");
    assert_eq!(
        recovered.pixels(),
        baseline.pixels(),
        "rebuilt Metal swapchain must render bit-identical RGBA pixels"
    );
}

#[cfg(feature = "skia-vulkan")]
#[test]
fn vulkan_live_direct_context_abandon_guards_entries_and_recovers_bit_identical() {
    use nativeview_abi::ColorRgba;

    use super::vulkan::VulkanSwapchain;
    use super::{GpuFramePresenter, GpuSurfaceConfig};
    use crate::PixelBuffer;

    let cfg = GpuSurfaceConfig {
        width: 160,
        height: 120,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Vulkan,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    let mut sw = match VulkanSwapchain::new_offscreen(cfg) {
        Ok(sw) => sw,
        Err(err) => {
            if std::env::var_os("NV_REQUIRE_VULKAN_PARITY").is_some() {
                panic!("NV_REQUIRE_VULKAN_PARITY set but Vulkan offscreen init failed: {err}");
            }
            return;
        }
    };
    let dl = sample_context_loss_scene();
    let clear = ColorRgba::rgb(15, 23, 42);
    sw.begin_frame().expect("vk begin baseline");
    sw.render_display_list(&dl, 1.0, clear, None)
        .expect("vk render baseline");
    sw.submit_frame().expect("vk submit baseline");
    sw.present_frame().expect("vk present baseline");
    let mut baseline = PixelBuffer::new(160, 120);
    sw.copy_to_pixel_buffer(&mut baseline)
        .expect("vk readback baseline");

    sw.inner_mut().direct_context_mut().abandon();
    assert!(sw.is_context_lost());
    assert!(sw.begin_frame().is_err_and(|e| e.is_context_lost()));
    assert!(sw.resize(160, 120, 1.0).is_err_and(|e| e.is_context_lost()));
    sw.evict_and_abandon_for_loss(GpuContextLossReason::ContextAbandoned);
    drop(sw);

    let mut rebuilt = VulkanSwapchain::new_offscreen(cfg).expect("rebuild Vulkan swapchain");
    rebuilt.begin_frame().expect("vk begin rebuilt");
    rebuilt
        .render_display_list(&dl, 1.0, clear, None)
        .expect("vk render rebuilt");
    rebuilt.submit_frame().expect("vk submit rebuilt");
    rebuilt.present_frame().expect("vk present rebuilt");
    let mut recovered = PixelBuffer::new(160, 120);
    rebuilt
        .copy_to_pixel_buffer(&mut recovered)
        .expect("vk readback recovered");
    assert_eq!(recovered.pixels(), baseline.pixels());
}

#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
#[test]
fn d3d12_live_direct_context_abandon_guards_entries_and_recovers_bit_identical() {
    use nativeview_abi::ColorRgba;

    use super::d3d12::D3D12Swapchain;
    use super::{GpuFramePresenter, GpuSurfaceConfig};
    use crate::PixelBuffer;

    let cfg = GpuSurfaceConfig {
        width: 160,
        height: 120,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Direct3D12,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    let mut sw = match D3D12Swapchain::new_offscreen(cfg) {
        Ok(sw) => sw,
        Err(_) => return,
    };
    let dl = sample_context_loss_scene();
    let clear = ColorRgba::rgb(15, 23, 42);
    sw.begin_frame().expect("d3d12 begin baseline");
    sw.render_display_list(&dl, 1.0, clear, None)
        .expect("d3d12 render baseline");
    sw.submit_frame().expect("d3d12 submit baseline");
    sw.present_frame().expect("d3d12 present baseline");
    let mut baseline = PixelBuffer::new(160, 120);
    sw.copy_to_pixel_buffer(&mut baseline)
        .expect("d3d12 readback baseline");

    sw.inner_mut().direct_context_mut().abandon();
    assert!(sw.is_context_lost());
    assert!(sw.begin_frame().is_err_and(|e| e.is_context_lost()));
    sw.evict_and_abandon_for_loss(GpuContextLossReason::ContextAbandoned);
    drop(sw);

    let mut rebuilt = D3D12Swapchain::new_offscreen(cfg).expect("rebuild D3D12 swapchain");
    rebuilt.begin_frame().expect("d3d12 begin rebuilt");
    rebuilt
        .render_display_list(&dl, 1.0, clear, None)
        .expect("d3d12 render rebuilt");
    rebuilt.submit_frame().expect("d3d12 submit rebuilt");
    rebuilt.present_frame().expect("d3d12 present rebuilt");
    let mut recovered = PixelBuffer::new(160, 120);
    rebuilt
        .copy_to_pixel_buffer(&mut recovered)
        .expect("d3d12 readback recovered");
    assert_eq!(recovered.pixels(), baseline.pixels());
}
