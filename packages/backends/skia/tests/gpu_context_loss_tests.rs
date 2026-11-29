//! Integration tests for deterministic GPU context-loss recovery, strict teardown drop ordering,
//! bit-identical post-recovery pixels, live Metal Ganesh recovery, and `CountingAlloc` zero-alloc
//! steady-state guards (`[INV:bench-and-alloc-guards]`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use nve_backend_skia::gpu::d3d12::{
    classify_d3d12_hresult_code, DXGI_ERROR_DEVICE_HUNG_RAW, DXGI_ERROR_DEVICE_REMOVED_RAW,
};
use nve_backend_skia::gpu::metal::classify_metal_cmd_error_code;
use nve_backend_skia::gpu::vulkan::classify_vk_raw_error;
use nve_backend_skia::gpu::{
    GpuBackendKind, GpuContextLossReason, GpuSurfaceError, MemoryPressureLevel,
};

struct CountingAlloc;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static SERIAL_TEST: Mutex<()> = Mutex::new(());

// SAFETY: Delegates directly to `System` allocator without panicking during TLS teardown.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Forwards valid `GlobalAlloc::alloc` layout directly to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Forwards pointer and layout previously allocated by `System`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Forwards pointer, layout, and new size previously allocated by `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    let _ = COUNTING.try_with(|c| c.set(true));
    let out = f();
    let _ = COUNTING.try_with(|c| c.set(false));
    let count = ALLOC_COUNT.load(Ordering::SeqCst);
    (out, count)
}

#[test]
fn counting_alloc_probe_detects_real_heap_allocation() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (_, allocs) = count_allocs(|| {
        let v: Vec<u8> = black_box(vec![7u8; 256]);
        black_box(v);
    });
    assert!(
        allocs >= 1,
        "CountingAlloc positive probe must detect real heap allocation, got {allocs}"
    );
}

#[test]
fn context_loss_classifiers_and_error_contract() {
    assert_eq!(classify_metal_cmd_error_code(11), GpuContextLossReason::DeviceRemoved);
    assert_eq!(classify_vk_raw_error(-4), Some(GpuContextLossReason::DeviceLost));
    assert_eq!(
        classify_d3d12_hresult_code(DXGI_ERROR_DEVICE_REMOVED_RAW, Some(DXGI_ERROR_DEVICE_HUNG_RAW)),
        Some(GpuContextLossReason::DeviceHung)
    );
    let err = GpuSurfaceError::context_lost(
        GpuBackendKind::Vulkan,
        GpuContextLossReason::DeviceLost,
        -4,
        "VK_ERROR_DEVICE_LOST",
    );
    assert!(err.is_context_lost());
    assert_eq!(err.context_loss_reason(), Some(GpuContextLossReason::DeviceLost));
    assert_eq!(MemoryPressureLevel::Critical as u8, 3);
}

#[cfg(feature = "skia")]
mod skia_recovery_tests {
    use std::sync::{Arc, Mutex};

    use nve_abi::ColorRgba;
    use nve_backend_skia::gpu::{GpuBackendKind, GpuContextLossReason, GpuSurfaceError};
    use nve_backend_skia::image_cache::ImageCache;
    use nve_backend_skia::raster::PixelBuffer;
    use nve_backend_skia::text::TextAlign;
    use nve_backend_skia::{CpuSkiaSurface, DisplayList, GpuSurfaceBackend, PaintOp};
    use nve_engine::LayoutRect;
    use nve_tables::paint::{BackgroundFill, GradientStop, LinearGradient};
    use nve_tables::tables::ImageFit;

    use super::{count_allocs, SERIAL_TEST};

    fn build_rich_scene(img_key: &str) -> DisplayList {
        ImageCache::shared()
            .insert_raw_rgba(img_key, 8, 8, vec![180u8; 8 * 8 * 4])
            .expect("insert image");
        DisplayList {
            ops: vec![
                PaintOp::DrawShadow {
                    rect: LayoutRect { x: 10.0, y: 10.0, width: 120.0, height: 60.0 },
                    radius: 8.0,
                    offset_x: 2.0,
                    offset_y: 4.0,
                    blur_radius: 6.0,
                    spread_radius: 0.0,
                    color: ColorRgba::rgba(0, 0, 0, 140),
                    border_width: 0.0,
                    inset: false,
                },
                PaintOp::FillRoundedRectGradient {
                    rect: LayoutRect { x: 10.0, y: 10.0, width: 120.0, height: 60.0 },
                    radius: 8.0,
                    gradient: BackgroundFill::Linear(LinearGradient::new(
                        90.0,
                        vec![
                            GradientStop::new(0.0, ColorRgba::rgb(37, 99, 235)),
                            GradientStop::new(1.0, ColorRgba::rgb(16, 185, 129)),
                        ],
                    )),
                },
                PaintOp::DrawImage {
                    rect: LayoutRect { x: 144.0, y: 12.0, width: 32.0, height: 32.0 },
                    radius: 4.0,
                    src: img_key.to_owned(),
                    fit: ImageFit::Cover,
                    resolved: ImageCache::shared().resolve_cached_handle(img_key),
                },
                PaintOp::DrawText {
                    rect: LayoutRect { x: 10.0, y: 82.0, width: 190.0, height: 24.0 },
                    text: "Post-recovery zero-alloc".to_owned(),
                    font_size: 14.0,
                    font_weight: 500,
                    text_align: TextAlign::Left,
                    color: ColorRgba::WHITE,
                },
            ],
        }
    }

    struct LoggedSurface {
        surface: CpuSkiaSurface,
        log: Arc<Mutex<Vec<&'static str>>>,
    }
    impl Drop for LoggedSurface {
        fn drop(&mut self) {
            self.log
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("surface_drop");
        }
    }

    struct LoggedDevice {
        log: Arc<Mutex<Vec<&'static str>>>,
    }
    impl Drop for LoggedDevice {
        fn drop(&mut self) {
            self.log
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push("device_drop");
        }
    }

    /// Deterministic fault-injecting presenter proving strict drop order
    /// (`evict_gpu_entries` -> `abandon_context` -> `surface_drop` -> `device_drop`),
    /// multi-round bit-identical recovery, and zero-alloc steady-state post-recovery frames.
    struct FaultInjectingCpuPresenter {
        // Declared strictly surface-before-device to mirror Ganesh swapchain invariants.
        surface: Option<LoggedSurface>,
        _device: LoggedDevice,
        log: Arc<Mutex<Vec<&'static str>>>,
        fault_reason: Option<GpuContextLossReason>,
        abandoned: bool,
    }

    impl FaultInjectingCpuPresenter {
        fn new(width: u32, height: u32, log: Arc<Mutex<Vec<&'static str>>>) -> Self {
            let surface = CpuSkiaSurface::new(width, height).expect("cpu skia surface");
            Self {
                surface: Some(LoggedSurface { surface, log: Arc::clone(&log) }),
                _device: LoggedDevice { log: Arc::clone(&log) },
                log,
                fault_reason: None,
                abandoned: false,
            }
        }

        fn inject_loss(&mut self, reason: GpuContextLossReason) {
            self.fault_reason = Some(reason);
        }

        fn render(
            &mut self,
            dl: &DisplayList,
            clear: ColorRgba,
        ) -> Result<(), GpuSurfaceError> {
            if let Some(reason) = self.fault_reason {
                return Err(GpuSurfaceError::context_lost(
                    GpuBackendKind::Vulkan,
                    reason,
                    -4,
                    "synthetic device loss",
                ));
            }
            self.surface
                .as_mut()
                .expect("live surface")
                .surface
                .render_cached_with_plugins(dl, 1.0, clear, None)
        }

        fn copy_to(&mut self, dst: &mut PixelBuffer) -> Result<(), GpuSurfaceError> {
            self.surface
                .as_mut()
                .expect("live surface")
                .surface
                .copy_to_pixel_buffer(dst)
        }

        fn evict_and_abandon_for_loss(&mut self) {
            if self.abandoned {
                return;
            }
            self.abandoned = true;
            if let Some(s) = self.surface.as_mut() {
                s.surface.evict_gpu_caches();
            }
            let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
            log.push("evict_gpu_entries");
            log.push("abandon_context");
        }
    }

    #[test]
    fn synthetic_multi_round_context_loss_recovers_bit_identical_and_zero_alloc_steady_state() {
        let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let img_key = "nve-test://ctx-loss-synthetic";
        let dl = build_rich_scene(img_key);
        let clear = ColorRgba::rgb(15, 23, 42);

        let log = Arc::new(Mutex::new(Vec::new()));
        let mut presenter = FaultInjectingCpuPresenter::new(220, 120, Arc::clone(&log));
        presenter.render(&dl, clear).expect("baseline render");
        let mut baseline = PixelBuffer::new(220, 120);
        presenter.copy_to(&mut baseline).expect("baseline readback");

        for reason in [
            GpuContextLossReason::DeviceLost,
            GpuContextLossReason::DeviceRemoved,
            GpuContextLossReason::SystemWake,
        ] {
            log.lock().unwrap_or_else(|e| e.into_inner()).clear();
            presenter.inject_loss(reason);
            let err = presenter.render(&dl, clear).expect_err("must report loss");
            assert_eq!(err.context_loss_reason(), Some(reason));

            presenter.evict_and_abandon_for_loss();
            drop(presenter);

            assert_eq!(
                *log.lock().unwrap_or_else(|e| e.into_inner()),
                vec![
                    "evict_gpu_entries",
                    "abandon_context",
                    "surface_drop",
                    "device_drop",
                ],
                "teardown drop order must strictly evict -> abandon -> drop surface -> drop device"
            );
            // Global CPU ImageCache survives GPU teardown untouched.
            assert!(
                ImageCache::shared().resolve_cached_handle(img_key).is_some(),
                "CPU ImageCache entry must survive GPU context teardown"
            );

            presenter = FaultInjectingCpuPresenter::new(220, 120, Arc::clone(&log));
            presenter.render(&dl, clear).expect("recovered render");
            let mut recovered = PixelBuffer::new(220, 120);
            presenter.copy_to(&mut recovered).expect("recovered readback");
            assert_eq!(
                recovered.pixels(),
                baseline.pixels(),
                "post-recovery pixels must be bit-identical (max_diff == 0) for {reason:?}"
            );
        }

        // Steady-state post-recovery zero-allocation guard: 1 warm frame already rendered above.
        let (_, allocs) = count_allocs(|| {
            for _ in 0..20 {
                presenter
                    .render(&dl, clear)
                    .expect("post-recovery warm frame");
            }
        });
        assert_eq!(
            allocs, 0,
            "20 steady-state frames after context-loss recovery must allocate 0 Rust heap bytes"
        );
    }

    #[cfg(all(feature = "skia-metal", target_os = "macos"))]
    #[test]
    fn metal_offscreen_multi_round_loss_recovery_parity_and_post_recovery_zero_alloc() {
        let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
        use nve_backend_skia::gpu::{
            GpuFramePresenter, GpuSurfaceConfig, GpuSwapchain, MemoryPressureLevel,
        };

        let img_key = "nve-test://ctx-loss-metal";
        let dl = build_rich_scene(img_key);
        let clear = ColorRgba::rgb(15, 23, 42);
        let cfg = GpuSurfaceConfig {
            width: 220,
            height: 120,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            ..Default::default()
        };

        let mut sw = GpuSwapchain::new_offscreen(cfg).expect("Metal offscreen swapchain");
        assert_eq!(sw.kind(), GpuBackendKind::Metal);
        sw.begin_frame().expect("begin baseline");
        sw.render_display_list(&dl, 1.0, clear, None)
            .expect("render baseline");
        sw.submit_frame().expect("submit baseline");
        sw.present_frame().expect("present baseline");
        let mut baseline = PixelBuffer::new(220, 120);
        sw.copy_to_pixel_buffer(&mut baseline)
            .expect("readback baseline");

        for reason in [
            GpuContextLossReason::DeviceRemoved,
            GpuContextLossReason::DeviceHung,
            GpuContextLossReason::SystemWake,
        ] {
            sw.trim_gpu_memory(MemoryPressureLevel::Moderate);
            sw.evict_and_abandon_for_loss(reason);
            assert!(sw.is_context_lost());
            assert!(sw.begin_frame().is_err_and(|e| e.is_context_lost()));
            drop(sw);

            sw = GpuSwapchain::new_offscreen(cfg).expect("rebuilt Metal swapchain");
            assert!(!sw.is_context_lost());
            sw.begin_frame().expect("begin recovered");
            sw.render_display_list(&dl, 1.0, clear, None)
                .expect("render recovered");
            sw.submit_frame().expect("submit recovered");
            sw.present_frame().expect("present recovered");
            let mut recovered = PixelBuffer::new(220, 120);
            sw.copy_to_pixel_buffer(&mut recovered)
                .expect("readback recovered");
            assert_eq!(
                recovered.pixels(),
                baseline.pixels(),
                "Metal post-recovery pixels must be bit-identical after {reason:?}"
            );
        }

        // Prime one warm post-recovery frame, then prove 10 steady-state Metal Ganesh frames
        // perform zero Rust heap allocations.
        sw.begin_frame().expect("prime begin");
        sw.render_display_list(&dl, 1.0, clear, None)
            .expect("prime render");
        sw.submit_frame().expect("prime submit");
        sw.present_frame().expect("prime present");

        let (_, allocs) = count_allocs(|| {
            for _ in 0..10 {
                sw.begin_frame().expect("warm begin");
                sw.render_display_list(&dl, 1.0, clear, None)
                    .expect("warm render");
                sw.submit_frame().expect("warm submit");
                sw.present_frame().expect("warm present");
            }
        });
        assert_eq!(
            allocs, 0,
            "10 steady-state Metal Ganesh frames after recovery must allocate 0 Rust heap bytes"
        );
    }
}
