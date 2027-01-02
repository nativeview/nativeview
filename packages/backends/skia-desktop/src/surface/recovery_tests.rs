//! Tests for Slice 1A GPU context-loss bounded recovery (`PresenterRecoveryState`),
//! `SurfaceWindow` drop-order proof, lazy single-`DirectContext` `DesktopSession`
//! (`OffscreenMode::HardwareWindow` / `CpuOnly`), and macOS wake/memory-pressure observers.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{ColorRgba, FrameId, SurfaceId, ValidatedEvents};
use nativeview_backend_skia::gpu::{GpuBackendKind, GpuContextLossReason, MemoryPressureLevel};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Layout, Visual};

use crate::macos_observers::{
    dispatch_memory_pressure_mask_to_level, DISPATCH_MEMORYPRESSURE_CRITICAL,
    DISPATCH_MEMORYPRESSURE_WARN,
};
use crate::recovery::{
    PresenterRecoveryState, RecoveryDecision, RECOVERY_BACKOFFS, RECOVERY_MAX_ATTEMPTS,
    RECOVERY_WINDOW,
};
use crate::session::{DesktopSession, OffscreenMode};
use crate::{DesktopApp, DesktopHostError};

struct SolidColorApp {
    wire: Vec<u8>,
}

impl SolidColorApp {
    fn new(color: ColorRgba) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            let child = NodeId::new(2, 0);
            let _ = tx.create_at(child);
            tx.set(child, Layout::WIDTH, Length::percent(100.0));
            tx.set(child, Layout::HEIGHT, Length::percent(100.0));
            tx.set(child, Visual::BACKGROUND, Rgba::rgb(color.r, color.g, color.b));
            tx.set_children(NodeId::ROOT, &[child]);
            tx.commit_into(&mut changes);
        }
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&store, &changes, &mut wire);
        Self { wire }
    }
}

impl DesktopApp for SolidColorApp {
    fn generation(&self) -> u64 {
        1
    }
    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        &self.wire
    }
    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }
    fn reload(&mut self, _p: &Path, _sid: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn recovery_state_machine_enforces_backoff_sliding_window_and_circuit_breaker() {
    let t0 = Instant::now();
    let mut state = PresenterRecoveryState::new(GpuBackendKind::Metal, true);

    assert_eq!(RECOVERY_MAX_ATTEMPTS, 3);
    assert_eq!(
        RECOVERY_BACKOFFS,
        [
            Duration::ZERO,
            Duration::from_millis(100),
            Duration::from_millis(500),
        ]
    );

    // Attempt 1: immediate rebuild (0 ms).
    assert_eq!(
        state.on_context_lost(GpuContextLossReason::DeviceLost, t0),
        RecoveryDecision::RebuildNow
    );
    assert_eq!(state.attempts_in_window, 1);
    assert_eq!(state.next_retry_at(), None);

    // Attempt 2 within 10s: scheduled 100 ms backoff.
    let t1 = t0 + Duration::from_secs(1);
    assert_eq!(
        state.on_context_lost(GpuContextLossReason::DeviceHung, t1),
        RecoveryDecision::ScheduleRetry(t1 + Duration::from_millis(100))
    );
    assert!(!state.take_due_retry(t1 + Duration::from_millis(99)));
    assert!(state.take_due_retry(t1 + Duration::from_millis(100)));
    assert!(!state.take_due_retry(t1 + Duration::from_millis(100)));

    // Attempt 3 within 10s: scheduled 500 ms backoff.
    let t2 = t0 + Duration::from_secs(2);
    assert_eq!(
        state.on_context_lost(GpuContextLossReason::DeviceRemoved, t2),
        RecoveryDecision::ScheduleRetry(t2 + Duration::from_millis(500))
    );
    assert!(state.take_due_retry(t2 + Duration::from_millis(500)));

    // Even if rebuild succeeded on attempt 3, a 4th loss inside the 10s window trips the circuit
    // breaker (guards against flapping drivers).
    state.on_rebuild_succeeded();
    assert_eq!(state.total_recoveries, 1);
    let t3 = t0 + Duration::from_secs(5);
    assert_eq!(
        state.on_context_lost(GpuContextLossReason::DeviceLost, t3),
        RecoveryDecision::DegradeToCpu
    );
    assert!(state.degraded_to_cpu);

    // OS sleep/wake re-arms exactly ONE hardware probe: matching `handle_system_wake`, a direct
    // `on_rebuild_failed` degrades back to CPU immediately (0 ms blank screen).
    let t4 = t0 + Duration::from_secs(6);
    assert!(state.on_system_wake(t4));
    assert!(!state.degraded_to_cpu);
    assert_eq!(state.attempts_in_window, RECOVERY_MAX_ATTEMPTS);
    assert_eq!(state.on_rebuild_failed(t4), RecoveryDecision::DegradeToCpu);
    assert!(state.degraded_to_cpu);
    assert_eq!(state.next_retry_at(), None);

    // After > 10 s sliding window expires, a fresh non-degraded loss resets the counter.
    state.degraded_to_cpu = false;
    let t_later = t4 + RECOVERY_WINDOW + Duration::from_millis(1);
    assert_eq!(
        state.on_context_lost(GpuContextLossReason::DeviceReset, t_later),
        RecoveryDecision::RebuildNow
    );
    assert_eq!(state.attempts_in_window, 1);
}

#[test]
fn recovery_state_rebuild_failed_backoff_expiry_and_suspend_mid_backoff() {
    let t0 = Instant::now();
    let mut state = PresenterRecoveryState::new(GpuBackendKind::Metal, true);

    // Real path: `on_context_lost -> RebuildNow -> on_rebuild_failed` x 3.
    assert_eq!(
        state.on_context_lost(GpuContextLossReason::DeviceLost, t0),
        RecoveryDecision::RebuildNow
    );
    assert_eq!(
        state.on_rebuild_failed(t0),
        RecoveryDecision::ScheduleRetry(t0 + Duration::from_millis(100))
    );
    let t1 = t0 + Duration::from_millis(100);
    assert!(state.take_due_retry(t1));
    assert_eq!(
        state.on_rebuild_failed(t1),
        RecoveryDecision::ScheduleRetry(t1 + Duration::from_millis(500))
    );
    let t2 = t1 + Duration::from_millis(500);
    assert!(state.take_due_retry(t2));
    assert_eq!(state.on_rebuild_failed(t2), RecoveryDecision::DegradeToCpu);
    assert!(state.degraded_to_cpu);

    // `on_rebuild_failed` after `RECOVERY_WINDOW` expiry (e.g. post-suspend resume): resets window,
    // counts the failed initial attempt (attempts_in_window == 1 -> 2), and starts at 100 ms.
    state.degraded_to_cpu = false;
    let t_expired = t2 + RECOVERY_WINDOW + Duration::from_millis(1);
    assert_eq!(
        state.on_rebuild_failed(t_expired),
        RecoveryDecision::ScheduleRetry(t_expired + Duration::from_millis(100))
    );
    assert_eq!(state.attempts_in_window, 2);

    // Suspending mid-backoff pauses the scheduled retry and prevents WaitUntil arming.
    state.mark_suspended();
    assert!(state.suspended);
    assert_eq!(state.next_retry_at(), None);
    assert!(!state.take_due_retry(t_expired + Duration::from_secs(1)));

    // Resuming and succeeding clears `suspended`.
    state.on_rebuild_succeeded();
    assert!(!state.suspended);
}

#[test]
fn frame0_prewarm_followed_by_ingest_frame_writes_live_frame1_screenshot() {
    use nativeview_backend_skia::PixelBuffer;
    use crate::session::new_shell_skia_replica_with_layout;
    use crate::LayoutEngineChoice;

    let frame0_red = ColorRgba::rgb(220, 38, 38);
    let frame1_green = ColorRgba::rgb(34, 197, 94);
    let vp = Viewport { width: 64.0, height: 48.0, scale_factor: 1.0 };

    // Simulate pre-warmed Frame-0 red pixels already stored in `PixelBuffer`.
    let mut prewarmed_buf = PixelBuffer::new(64, 48);
    prewarmed_buf.clear(frame0_red);
    let layout = LayoutEngineChoice::Taffy.build_layout_engine().expect("taffy");
    let replica = new_shell_skia_replica_with_layout(SurfaceId::ROOT, vp, layout);

    let mut session = DesktopSession::from_parts(
        SolidColorApp::new(frame1_green),
        replica,
        prewarmed_buf,
        Vec::new(),
        SurfaceId::ROOT,
        vp,
        ColorRgba::BLACK,
        false,
    );
    assert_eq!(
        session.pixel_buffer().get_rgb(32, 24),
        Some((frame0_red.r, frame0_red.g, frame0_red.b))
    );

    // `DesktopWindowHost::new` calls `ingest_frame()` without rasterizing immediately.
    session.ingest_frame().expect("ingest live frame 1");

    // `write_screenshot()` must detect `pixel_buffer_dirty` and export live Frame-1 green pixels!
    let tmp = std::env::temp_dir().join(format!(
        "nv-slice1a-frame0-dirty-{}.ppm",
        std::process::id()
    ));
    session.write_screenshot(&tmp).expect("write live screenshot");
    let ppm = std::fs::read(&tmp).expect("read ppm");
    let _ = std::fs::remove_file(&tmp);
    let header = b"P6\n64 48\n255\n";
    assert!(ppm.starts_with(header), "expected P6 PPM header");
    let pixels = &ppm[header.len()..];
    let center_off = ((24 * 64) + 32) * 3;
    assert_eq!(
        &pixels[center_off..center_off + 3],
        &[frame1_green.r, frame1_green.g, frame1_green.b],
        "write_screenshot must export live Frame-1 pixels, not stale Frame-0 pre-warm pixels"
    );
}

#[test]
fn recovery_state_degrades_immediately_for_non_hardware_backend() {
    let t0 = Instant::now();
    let mut state = PresenterRecoveryState::new(GpuBackendKind::CpuRaster, true);
    assert_eq!(
        state.on_context_lost(GpuContextLossReason::DeviceLost, t0),
        RecoveryDecision::DegradeToCpu
    );
    assert!(!state.on_system_wake(t0 + Duration::from_secs(1)));
}

#[test]
fn surface_window_field_order_drops_presenter_and_a11y_strictly_before_window() {
    struct DropTag {
        label: &'static str,
        log: Arc<Mutex<Vec<&'static str>>>,
    }
    impl Drop for DropTag {
        fn drop(&mut self) {
            self.log.lock().unwrap().push(self.label);
        }
    }
    struct MockSurfaceWindow {
        _presenter: DropTag,
        _a11y_adapter: DropTag,
        _window: DropTag,
    }

    let log = Arc::new(Mutex::new(Vec::new()));
    {
        let _sw = MockSurfaceWindow {
            _presenter: DropTag { label: "presenter", log: Arc::clone(&log) },
            _a11y_adapter: DropTag { label: "a11y_adapter", log: Arc::clone(&log) },
            _window: DropTag { label: "window", log: Arc::clone(&log) },
        };
    }
    assert_eq!(*log.lock().unwrap(), vec!["presenter", "a11y_adapter", "window"]);
}

#[test]
fn hardware_window_session_skips_offscreen_gpu_surface_and_pixel_buffer_but_supports_screenshots() {
    let color = ColorRgba::rgb(34, 197, 94);
    let mut session = DesktopSession::new(
        SolidColorApp::new(color),
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );

    // Lazy creation: zero eager offscreen GpuSurface and zero PixelBuffer bytes.
    assert_eq!(session.offscreen_mode(), OffscreenMode::Lazy);
    assert!(!session.has_offscreen_gpu_surface());
    assert_eq!(session.pixel_buffer().width(), 0);
    assert_eq!(session.pixel_buffer().height(), 0);
    assert_eq!(session.physical_size(), (320, 240));

    // Ingesting Frame 1 before window attach must NOT create an offscreen GpuSurface or PixelBuffer.
    session.ingest_frame().expect("ingest frame 1");
    assert!(!session.has_offscreen_gpu_surface());
    assert_eq!(session.pixel_buffer().width(), 0);

    // Attaching a hardware window keeps GPU surface & PixelBuffer strictly unallocated across resize & render.
    session.set_offscreen_mode(OffscreenMode::HardwareWindow);
    session.resize(1920, 1080, 2.0).expect("hardware resize");
    session.render_and_rasterize().expect("hardware render");
    assert_eq!(session.physical_size(), (1920, 1080));
    assert_eq!(session.pixel_buffer().width(), 0);
    assert_eq!(session.pixel_buffer().height(), 0);
    assert!(!session.has_offscreen_gpu_surface());

    // On-demand screenshot still succeeds cleanly without retaining persistent CPU/GPU buffers.
    let tmp = std::env::temp_dir().join(format!(
        "nv-slice1a-hw-shot-{}.png",
        std::process::id()
    ));
    session.write_screenshot(&tmp).expect("on-demand screenshot");
    let png_bytes = std::fs::read(&tmp).expect("read screenshot");
    let _ = std::fs::remove_file(&tmp);
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "valid PNG signature");
    assert_eq!(session.pixel_buffer().width(), 0);
    assert!(!session.has_offscreen_gpu_surface());

    // Degrading to CpuOnly skips redundant PixelBuffer + offscreen GpuSurface and renders
    // zero-copy directly into softbuffer's u32 pixel slice via `present_to_softbuffer_pixels`.
    session.set_offscreen_mode(OffscreenMode::CpuOnly);
    session.resize(160, 120, 1.0).expect("cpu resize");
    session.render_and_rasterize().expect("cpu render");
    assert_eq!(session.pixel_buffer().width(), 0);
    assert_eq!(session.pixel_buffer().height(), 0);
    assert!(!session.has_offscreen_gpu_surface());
    assert!(!session.active_backend().is_hardware());
    let renderer = nativeview_backend_skia::SkiaCanvasRenderer::new();
    let mut softbuf = vec![0u32; 160 * 120];
    let tel = session
        .present_to_softbuffer_pixels(
            &renderer,
            &mut softbuf,
            160,
            120,
            Some(std::sync::Arc::from("test fallback")),
        )
        .expect("zero-copy softbuffer present");
    assert_eq!(tel.backend, GpuBackendKind::CpuRaster);
    assert_eq!(tel.fallback_reason.as_deref(), Some("test fallback"));
    let center = softbuf[60 * 160 + 80] & 0x00FF_FFFF;
    let expected = ((color.r as u32) << 16) | ((color.g as u32) << 8) | (color.b as u32);
    assert_eq!(center, expected);
}

#[test]
fn memory_pressure_bitmask_maps_correctly() {
    assert_eq!(dispatch_memory_pressure_mask_to_level(0), None);
    assert_eq!(
        dispatch_memory_pressure_mask_to_level(DISPATCH_MEMORYPRESSURE_WARN),
        Some(MemoryPressureLevel::Moderate)
    );
    assert_eq!(
        dispatch_memory_pressure_mask_to_level(DISPATCH_MEMORYPRESSURE_CRITICAL),
        Some(MemoryPressureLevel::Critical)
    );
    assert_eq!(
        dispatch_memory_pressure_mask_to_level(
            DISPATCH_MEMORYPRESSURE_WARN | DISPATCH_MEMORYPRESSURE_CRITICAL
        ),
        Some(MemoryPressureLevel::Critical)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_system_observers_install_and_drop_cleanly() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use objc2_app_kit::{
        NSWindowDidDeminiaturizeNotification, NSWorkspace,
        NSWorkspaceActiveSpaceDidChangeNotification,
    };
    use objc2_foundation::{ns_string, NSNotificationCenter};

    use crate::macos_observers::MacOsSystemObservers;
    use crate::multi_window::HostWakeEvent;

    for _ in 0..3 {
        let obs = MacOsSystemObservers::install(Arc::new(|_ev| {}));
        drop(obs);
    }

    let visibility_hits = Arc::new(AtomicUsize::new(0));
    let hits = Arc::clone(&visibility_hits);
    let obs = MacOsSystemObservers::install(Arc::new(move |ev| {
        if matches!(ev, HostWakeEvent::WindowVisibilityChanged) {
            hits.fetch_add(1, Ordering::SeqCst);
        }
    }));

    objc2::rc::autoreleasepool(|_| {
        let app_center = NSNotificationCenter::defaultCenter();
        let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: Posting standard AppKit notifications with `object: None` synchronously invokes
        // registered observers on the posting thread without requiring an NSWindow.
        unsafe {
            app_center.postNotificationName_object(NSWindowDidDeminiaturizeNotification, None);
            app_center.postNotificationName_object(ns_string!("NSApplicationDidUnhideNotification"), None);
            ws_center.postNotificationName_object(NSWorkspaceActiveSpaceDidChangeNotification, None);
        }
        assert_eq!(
            visibility_hits.load(Ordering::SeqCst),
            3,
            "deminiaturize, unhide, and active-Space notifications must all emit WindowVisibilityChanged"
        );

        drop(obs);
        // SAFETY: Posting standard AppKit notifications with `object: None` is safe and confirms
        // `Drop` unregistered the observer from both notification centers.
        unsafe {
            app_center.postNotificationName_object(NSWindowDidDeminiaturizeNotification, None);
            ws_center.postNotificationName_object(NSWorkspaceActiveSpaceDidChangeNotification, None);
        }
        assert_eq!(visibility_hits.load(Ordering::SeqCst), 3);
    });
}
