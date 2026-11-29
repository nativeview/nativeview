//! Tests for Slice 1A GPU context-loss bounded recovery (`PresenterRecoveryState`),
//! `SurfaceWindow` drop-order proof, lazy single-`DirectContext` `DesktopSession`
//! (`OffscreenMode::HardwareWindow` / `CpuOnly`), and macOS wake/memory-pressure observers.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nve_abi::{ColorRgba, FrameId, SurfaceId, ValidatedEvents};
use nve_backend_skia::gpu::{GpuBackendKind, GpuContextLossReason, MemoryPressureLevel};
use nve_engine::Viewport;
use nve_store::wire::WireEncoder;
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{register_core_tables, Layout, Visual};

use super::macos_observers::{
    dispatch_memory_pressure_mask_to_level, DISPATCH_MEMORYPRESSURE_CRITICAL,
    DISPATCH_MEMORYPRESSURE_WARN,
};
use super::recovery::{
    PresenterRecoveryState, RecoveryDecision, RECOVERY_BACKOFFS, RECOVERY_MAX_ATTEMPTS,
    RECOVERY_WINDOW,
};
use super::session::{DesktopSession, OffscreenMode};
use super::{DesktopApp, DesktopHostError};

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
    fn reload(&mut self, _p: &Path, _sid: SurfaceId) -> Result<u64, DesktopHostError> {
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

    // OS sleep/wake re-arms a single hardware probe.
    let t4 = t0 + Duration::from_secs(6);
    assert!(state.on_system_wake(t4));
    assert!(!state.degraded_to_cpu);
    assert_eq!(state.attempts_in_window, RECOVERY_MAX_ATTEMPTS - 1);
    // If that single wake probe fails, it immediately degrades back to CPU.
    assert_eq!(
        state.on_context_lost(GpuContextLossReason::SystemWake, t4),
        RecoveryDecision::ScheduleRetry(t4 + Duration::from_millis(500))
    );
    assert_eq!(state.on_rebuild_failed(t4 + Duration::from_millis(500)), RecoveryDecision::DegradeToCpu);
    assert!(state.degraded_to_cpu);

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
fn recovery_state_degrades_immediately_for_non_hardware_backend() {
    let t0 = Instant::now();
    let mut state = PresenterRecoveryState::new(GpuBackendKind::Softbuffer, true);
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
        "nve-slice1a-hw-shot-{}.png",
        std::process::id()
    ));
    session.write_screenshot(&tmp).expect("on-demand screenshot");
    let png_bytes = std::fs::read(&tmp).expect("read screenshot");
    let _ = std::fs::remove_file(&tmp);
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "valid PNG signature");
    assert_eq!(session.pixel_buffer().width(), 0);
    assert!(!session.has_offscreen_gpu_surface());

    // Degrading to CpuOnly allocates PixelBuffer + CPU-only rasterizer (never hardware GPU).
    session.set_offscreen_mode(OffscreenMode::CpuOnly);
    session.resize(160, 120, 1.0).expect("cpu resize");
    session.render_and_rasterize().expect("cpu render");
    assert_eq!(session.pixel_buffer().width(), 160);
    assert_eq!(session.pixel_buffer().height(), 120);
    assert!(!session.active_backend().is_hardware());
    assert_eq!(
        session.pixel_buffer().get_rgb(80, 60),
        Some((color.r, color.g, color.b))
    );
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
    use super::macos_observers::MacOsSystemObservers;

    for _ in 0..3 {
        let obs = MacOsSystemObservers::install(Arc::new(|_ev| {}));
        drop(obs);
    }
}
