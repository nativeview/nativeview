//! Randomized property tests for `negotiate_format`, 3A clamping, and `lifecycle.rs` policies,
//! plus a multi-threaded 10,000-frame `FrameBackpressureGate` + `NativeCamera`
//! `CameraFrameProcessor` drop-newest soak test.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

use nativeview_camera::{
    negotiate_format, validate_and_clamp_manual_exposure, validate_and_clamp_white_balance,
    validate_and_clamp_zoom_ramp, CameraConstraint, CameraConstraintKind, CameraDeviceInfo,
    CameraDimensions, CameraErrorCode, CameraFormatInfo, CameraFrameProcessor,
    CameraInterruptionReason, CameraLensKind, CameraPixelFormatKind, CameraPosition,
    CameraSessionState, CameraStabilizationMode, CameraThermalState, CameraWhiteBalanceMode,
    CpuFrameDesc, DiskSpacePolicy, DiskStopDecision, FrameBackpressureGate, FrameColorRange,
    FrameSourceId,
    FrameColorSpace, FrameLease, FramePixelFormat, FrameTransfer, InterruptionStateMachine,
    NativeCamera, NvFramePlane, ThermalDegradationPolicy, MAX_WB_TEMPERATURE_K, MAX_WB_TINT,
    MAX_ZOOM_RAMP_RATE, MIN_WB_TEMPERATURE_K, MIN_WB_TINT, MIN_ZOOM_RAMP_RATE,
};
use nativeview_host_services::ServiceError;

struct Rng64(u64);

impl Rng64 {
    const fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_u32(&mut self) -> u32 {
        self.next_u64() as u32
    }

    fn range_u32(&mut self, lo: u32, hi: u32) -> u32 {
        lo + (self.next_u32() % (hi - lo + 1))
    }

    fn range_f32(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = (self.next_u32() as f64) / (u32::MAX as f64);
        (lo as f64 + unit * ((hi - lo) as f64)) as f32
    }

    fn coin(&mut self) -> bool {
        (self.next_u64() & 1) != 0
    }
}

fn sample_device(supports_3a: bool, supports_wb: bool) -> CameraDeviceInfo {
    CameraDeviceInfo {
        id: "prop-dev".into(),
        name: "Prop Cam".into(),
        position: CameraPosition::Back,
        lens_kind: CameraLensKind::Wide,
        has_flash: true,
        has_torch: true,
        is_multi_cam: true,
        min_zoom: 0.5,
        max_zoom: 15.0,
        neutral_zoom: 1.0,
        min_exposure_bias: -3.0,
        max_exposure_bias: 3.0,
        sensor_orientation_deg: 90,
        min_iso: 50.0,
        max_iso: 6400.0,
        min_exposure_duration_ns: 100_000,
        max_exposure_duration_ns: 500_000_000,
        supports_manual_3a: supports_3a,
        supports_wb_gains: supports_wb,
        supports_raw: true,
        virtual_switch_over_zoom_factors: vec![2.0, 6.0],
    }
}

#[test]
fn property_negotiate_format_randomized_1200_cases_never_panics_and_stays_deterministic() {
    let mut rng = Rng64::new(0xCAFE_BABE_1234_5678);
    let pfs = [
        CameraPixelFormatKind::Nv12,
        CameraPixelFormatKind::P010,
        CameraPixelFormatKind::Bgra8,
        CameraPixelFormatKind::Rgba8,
        CameraPixelFormatKind::Yuv420_888,
    ];
    let stabs = [
        CameraStabilizationMode::Off,
        CameraStabilizationMode::Standard,
        CameraStabilizationMode::Cinematic,
        CameraStabilizationMode::Auto,
    ];
    let kinds = [
        CameraConstraintKind::PhotoResolution,
        CameraConstraintKind::VideoResolution,
        CameraConstraintKind::Fps,
        CameraConstraintKind::VideoHdr,
        CameraConstraintKind::PhotoHdr,
        CameraConstraintKind::Stabilization,
        CameraConstraintKind::LowLightBoost,
    ];

    for _ in 0..1_200 {
        let n_fmts = rng.range_u32(0, 8) as usize;
        let mut formats = Vec::with_capacity(n_fmts);
        for i in 0..n_fmts {
            let min_fps = match rng.range_u32(0, 9) {
                0 => f32::NAN,
                1 => -5.0,
                _ => rng.range_f32(1.0, 60.0),
            };
            let max_fps = match rng.range_u32(0, 9) {
                0 => f32::INFINITY,
                1 => f32::NAN,
                _ => rng.range_f32(15.0, 240.0),
            };
            let stab_len = rng.range_u32(0, 4) as usize;
            let mut sup_stab = Vec::with_capacity(stab_len);
            for _ in 0..stab_len {
                sup_stab.push(stabs[rng.range_u32(0, 3) as usize]);
            }
            let pw = rng.range_u32(0, 8064);
            let ph = rng.range_u32(0, 6048);
            formats.push(CameraFormatInfo {
                format_id: (i as u32) + 1,
                photo_width: pw,
                photo_height: ph,
                supported_photo_dimensions: if pw > 0 && ph > 0 {
                    vec![CameraDimensions { width: pw, height: ph }]
                } else {
                    Vec::new()
                },
                video_width: rng.range_u32(0, 3840),
                video_height: rng.range_u32(0, 2160),
                min_fps,
                max_fps,
                supports_video_hdr: rng.coin(),
                supports_photo_hdr: rng.coin(),
                supports_low_light_boost: rng.coin(),
                pixel_format: pfs[rng.range_u32(0, 4) as usize],
                supported_stabilization: sup_stab,
            });
        }

        let n_cons = rng.range_u32(0, 6) as usize;
        let mut constraints = Vec::with_capacity(n_cons);
        for _ in 0..n_cons {
            let tfps = match rng.range_u32(0, 8) {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2 => -30.0,
                _ => rng.range_f32(0.0, 240.0),
            };
            constraints.push(CameraConstraint {
                kind: kinds[rng.range_u32(0, 6) as usize],
                target_width: rng.range_u32(0, 4096),
                target_height: rng.range_u32(0, 3072),
                target_fps: tfps,
                target_bool: rng.coin(),
                stabilization: stabs[rng.range_u32(0, 3) as usize],
            });
        }

        let a = negotiate_format(&formats, &constraints);
        let b = negotiate_format(&formats, &constraints);
        assert_eq!(a, b, "negotiate_format must be strictly deterministic");

        if formats.is_empty() {
            assert_eq!(a.format_index, None);
            assert_eq!(a.format_id, None);
        } else {
            let idx = a.format_index.expect("non-empty format list must select an index").0;
            assert!(idx < formats.len());
            assert_eq!(a.format_id.map(|v| v.0), Some(formats[idx].format_id));
            assert!(a.effective_fps.is_finite() && a.effective_fps >= 0.0);
        }
    }
}

#[test]
fn property_manual_3a_wb_and_zoom_ramp_clamping_1000_cases() {
    let mut rng = Rng64::new(0xDEAD_BEEF_9001);
    let dev = sample_device(true, true);
    let no_3a = sample_device(false, false);

    // Unsupported hardware must fail honestly.
    assert!(matches!(
        validate_and_clamp_manual_exposure(200.0, 10_000_000, &no_3a),
        Err(ServiceError::Unsupported)
    ));
    assert!(matches!(
        validate_and_clamp_white_balance(CameraWhiteBalanceMode::Manual, 5500.0, 0.0, &no_3a),
        Err(ServiceError::Unsupported)
    ));
    // Non-manual WB modes succeed even without WB gains support.
    assert!(
        validate_and_clamp_white_balance(CameraWhiteBalanceMode::Auto, 5000.0, 0.0, &no_3a).is_ok()
    );
    assert!(
        validate_and_clamp_white_balance(CameraWhiteBalanceMode::Locked, 5000.0, 0.0, &no_3a)
            .is_ok()
    );

    // Invalid inputs rejected.
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -10.0] {
        assert!(matches!(
            validate_and_clamp_manual_exposure(bad, 10_000_000, &dev),
            Err(ServiceError::InvalidArg(_))
        ));
        assert!(matches!(
            validate_and_clamp_white_balance(CameraWhiteBalanceMode::Manual, bad, 0.0, &dev),
            Err(ServiceError::InvalidArg(_))
        ));
        assert!(matches!(
            validate_and_clamp_zoom_ramp(bad, 2.0, &dev),
            Err(ServiceError::InvalidArg(_))
        ));
        assert!(matches!(
            validate_and_clamp_zoom_ramp(2.0, bad, &dev),
            Err(ServiceError::InvalidArg(_))
        ));
    }
    assert!(matches!(
        validate_and_clamp_manual_exposure(200.0, 0, &dev),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        validate_and_clamp_white_balance(CameraWhiteBalanceMode::Manual, 5500.0, f32::NAN, &dev),
        Err(ServiceError::InvalidArg(_))
    ));

    for _ in 0..1_000 {
        let iso = rng.range_f32(0.01, 50_000.0);
        let dur = (rng.next_u64() % 2_000_000_000).max(1);
        let exp = validate_and_clamp_manual_exposure(iso, dur, &dev).unwrap();
        assert!((dev.min_iso..=dev.max_iso).contains(&exp.iso));
        assert!(
            (dev.min_exposure_duration_ns..=dev.max_exposure_duration_ns)
                .contains(&exp.duration_ns)
        );

        let temp = rng.range_f32(100.0, 40_000.0);
        let tint = rng.range_f32(-500.0, 500.0);
        let wb = validate_and_clamp_white_balance(CameraWhiteBalanceMode::Manual, temp, tint, &dev)
            .unwrap();
        assert!((MIN_WB_TEMPERATURE_K..=MAX_WB_TEMPERATURE_K).contains(&wb.temperature_k));
        assert!((MIN_WB_TINT..=MAX_WB_TINT).contains(&wb.tint));

        let zoom = rng.range_f32(0.01, 50.0);
        let rate = rng.range_f32(0.001, 200.0);
        let ramp = validate_and_clamp_zoom_ramp(zoom, rate, &dev).unwrap();
        assert!((dev.min_zoom..=dev.max_zoom).contains(&ramp.zoom));
        assert!((MIN_ZOOM_RAMP_RATE..=MAX_ZOOM_RAMP_RATE).contains(&ramp.rate));
    }
}

#[test]
fn property_lifecycle_thermal_interruption_and_disk_policy() {
    let mut rng = Rng64::new(0x0123_4567_89AB_CDEF);
    let thermal = ThermalDegradationPolicy::default();

    // Thermal policy must be monotonically non-increasing in FPS and never raise caps as heat rises.
    for _ in 0..500 {
        let req_fps = rng.range_f32(1.0, 240.0);
        let nom = thermal.evaluate(CameraThermalState::Nominal, req_fps, true, true, true);
        let fair = thermal.evaluate(CameraThermalState::Fair, req_fps, true, true, true);
        let ser = thermal.evaluate(CameraThermalState::Serious, req_fps, true, true, true);
        let crit = thermal.evaluate(CameraThermalState::Critical, req_fps, true, true, true);

        assert!(nom.max_fps >= fair.max_fps);
        assert!(fair.max_fps >= ser.max_fps);
        assert!(ser.max_fps >= crit.max_fps);
        assert!(!nom.disable_hdr && ser.disable_hdr && crit.disable_hdr);
        assert!(!nom.disable_multi_cam && ser.disable_multi_cam && crit.disable_multi_cam);
        assert!(!nom.pause_recording && !ser.pause_recording && crit.pause_recording);
        assert!(!nom.emit_warning && ser.emit_warning && crit.emit_warning);
    }

    // Interruption state machine invariants.
    let reasons = [
        CameraInterruptionReason::Backgrounded,
        CameraInterruptionReason::InUseByAnotherClient,
        CameraInterruptionReason::SystemPressure,
        CameraInterruptionReason::DeviceDisconnected,
        CameraInterruptionReason::Unknown,
    ];
    for &reason in &reasons {
        for &was_rec in &[false, true] {
            let mut sm = InterruptionStateMachine::new(true);
            sm.set_recording(was_rec);
            let act = sm.on_interrupted(reason);
            assert_eq!(act.next_state, CameraSessionState::Interrupted);
            assert_eq!(sm.state(), CameraSessionState::Interrupted);
            assert!(act.pause_capture);

            // Duplicate interruption while already interrupted is idempotent (no double pause).
            let dup = sm.on_interrupted(reason);
            assert!(!dup.pause_capture && !dup.pause_recording);

            if reason == CameraInterruptionReason::DeviceDisconnected {
                assert!(act.release_hardware);
                assert_eq!(act.pause_recording, was_rec);
                let end = sm.on_interruption_ended();
                assert_eq!(end.next_state, CameraSessionState::Ready);
                assert_eq!(sm.last_reason(), None);
                assert!(!end.resume_capture && !end.resume_recording);
            } else {
                assert!(!act.release_hardware);
                assert_eq!(act.pause_recording, was_rec);
                let end = sm.on_interruption_ended();
                assert_eq!(end.next_state, CameraSessionState::Active);
                assert!(end.resume_capture);
                assert_eq!(end.resume_recording, was_rec);
                assert_eq!(sm.state(), CameraSessionState::Active);
                // Second end is a no-op.
                let end2 = sm.on_interruption_ended();
                assert!(!end2.resume_capture && !end2.resume_recording);
            }

            let closed = sm.on_close();
            assert_eq!(closed.next_state, CameraSessionState::Closed);
            assert!(closed.release_hardware);
            assert_eq!(sm.state(), CameraSessionState::Closed);
        }
    }

    // DiskSpacePolicy monotonicity & overflow safety.
    let disk = DiskSpacePolicy::new(100 * 1024 * 1024, 50 * 1024 * 1024, 500 * 1024 * 1024);
    assert_eq!(CameraErrorCode::DiskFull as u32, 1001);
    assert_eq!(disk.can_start_recording(0), Err(CameraErrorCode::DiskFull));
    assert_eq!(
        disk.can_start_recording(disk.min_start_bytes - 1),
        Err(CameraErrorCode::DiskFull)
    );
    assert_eq!(disk.can_start_recording(disk.min_start_bytes), Ok(()));
    assert_eq!(
        disk.should_stop_recording(disk.min_stop_bytes - 1, 0),
        DiskStopDecision::StopDiskFull
    );
    assert_eq!(
        disk.should_stop_recording(disk.min_stop_bytes, disk.max_file_size_bytes),
        DiskStopDecision::StopMaxFileSize
    );
    assert_eq!(
        disk.should_stop_recording(disk.min_stop_bytes, 1_000),
        DiskStopDecision::Continue
    );
    assert_eq!(disk.estimated_remaining_ms(u64::MAX, 0, 0), None);
    assert_eq!(disk.estimated_remaining_ms(0, 8_000_000, 128_000), Some(0));
    assert!(disk.estimated_remaining_ms(u64::MAX, 1, 0).is_some());

    for _ in 0..500 {
        let a = rng.next_u64() % (2 * 1024 * 1024 * 1024);
        let b = a.saturating_add(rng.next_u64() % (1024 * 1024 * 1024));
        let v_bps = rng.range_u32(100_000, 100_000_000);
        let a_bps = rng.range_u32(0, 512_000);
        let rem_a = disk.estimated_remaining_ms(a, v_bps, a_bps).unwrap();
        let rem_b = disk.estimated_remaining_ms(b, v_bps, a_bps).unwrap();
        assert!(rem_b >= rem_a, "remaining ms must be monotonic with free bytes");
    }
}

fn make_cpu_lease(seq: u64) -> FrameLease {
    let buf = vec![0xA5u8; 16 * 16 * 4].into_boxed_slice();
    FrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: 16,
            height: 16,
            pixel_format: FramePixelFormat::Bgra8,
            color_space: FrameColorSpace::Srgb,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(1),
            timestamp_ns: seq.saturating_mul(16_666_667),
            frame_seq: seq,
            planes: [
                NvFramePlane {
                    offset: 0,
                    stride_bytes: 16 * 4,
                    pixel_stride: 4,
                    _pad: 0,
                },
                NvFramePlane::default(),
                NvFramePlane::default(),
            ],
        },
        buf,
    )
    .expect("cpu frame lease")
}

struct SoakProcessor {
    active: AtomicUsize,
    peak: AtomicUsize,
    seen: AtomicU64,
}

impl CameraFrameProcessor for SoakProcessor {
    fn on_frame(&self, frame: &FrameLease) {
        let cur = self.active.fetch_add(1, Ordering::AcqRel) + 1;
        let mut prev = self.peak.load(Ordering::Relaxed);
        while cur > prev {
            match self.peak.compare_exchange_weak(
                prev,
                cur,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => prev = actual,
            }
        }
        let guard = frame.map_cpu().expect("map cpu frame");
        assert_eq!(guard.plane_count(), 1);
        std::hint::black_box(guard.plane(0).expect("plane 0")[0]);
        drop(guard);
        thread::yield_now();
        self.seen.fetch_add(1, Ordering::Relaxed);
        self.active.fetch_sub(1, Ordering::AcqRel);
    }
}

#[test]
fn multithreaded_10k_frame_backpressure_gate_and_native_camera_soak() {
    const THREADS: usize = 4;
    const PER_THREAD: usize = 2_500;
    const TOTAL: u64 = (THREADS * PER_THREAD) as u64;
    const CAP: u32 = 2;

    // 1. Direct FrameBackpressureGate soak: 4 threads x 2,500 frames = 10,000 frames, cap = 2.
    let gate = Arc::new(FrameBackpressureGate::new(CAP));
    let gate_active = Arc::new(AtomicUsize::new(0));
    let gate_peak = Arc::new(AtomicUsize::new(0));
    let gate_acquired = Arc::new(AtomicU64::new(0));
    let barrier = Arc::new(Barrier::new(THREADS));

    let mut handles = Vec::with_capacity(THREADS);
    for _ in 0..THREADS {
        let g = Arc::clone(&gate);
        let act = Arc::clone(&gate_active);
        let pk = Arc::clone(&gate_peak);
        let acq = Arc::clone(&gate_acquired);
        let bar = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            bar.wait();
            for _ in 0..PER_THREAD {
                if let Some(_permit) = g.try_acquire() {
                    let cur = act.fetch_add(1, Ordering::AcqRel) + 1;
                    let mut prev = pk.load(Ordering::Relaxed);
                    while cur > prev {
                        match pk.compare_exchange_weak(prev, cur, Ordering::AcqRel, Ordering::Relaxed)
                        {
                            Ok(_) => break,
                            Err(actual) => prev = actual,
                        }
                    }
                    thread::yield_now();
                    acq.fetch_add(1, Ordering::Relaxed);
                    act.fetch_sub(1, Ordering::AcqRel);
                }
            }
        }));
    }
    for h in handles {
        h.join().expect("gate soak worker");
    }
    assert_eq!(gate.in_flight(), 0, "zero leaked backpressure permits");
    assert!(
        gate_peak.load(Ordering::Relaxed) <= CAP as usize,
        "peak concurrent permits {} must never exceed cap {CAP}",
        gate_peak.load(Ordering::Relaxed)
    );
    assert_eq!(
        gate_acquired.load(Ordering::Relaxed) + gate.dropped_frames(),
        TOTAL,
        "acquired + dropped must equal exact total frame count"
    );

    // 2. Full NativeCamera + CameraFrameProcessor drop-newest soak: 10,000 frames across 4 threads.
    let camera = Arc::new(NativeCamera::with_max_in_flight(CAP));
    let proc = Arc::new(SoakProcessor {
        active: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
        seen: AtomicU64::new(0),
    });
    let handler_calls = Arc::new(AtomicU64::new(0));
    let hc = Arc::clone(&handler_calls);
    camera.set_frame_handler(Some(Arc::new(move |_sid, _lease| {
        hc.fetch_add(1, Ordering::Relaxed);
    })));
    camera.set_frame_processor(Some(proc.clone()));

    let base_lease = make_cpu_lease(1);
    let cam_barrier = Arc::new(Barrier::new(THREADS));
    let mut cam_handles = Vec::with_capacity(THREADS);
    for _ in 0..THREADS {
        let cam = Arc::clone(&camera);
        let lease = base_lease.clone();
        let bar = Arc::clone(&cam_barrier);
        cam_handles.push(thread::spawn(move || {
            bar.wait();
            for _ in 0..PER_THREAD {
                let _ = cam.dispatch_frame(1, lease.clone());
            }
        }));
    }
    for h in cam_handles {
        h.join().expect("native camera soak worker");
    }

    assert_eq!(camera.in_flight_frames(), 0, "in_flight must return to 0");
    assert!(
        proc.peak.load(Ordering::Relaxed) <= CAP as usize,
        "processor peak concurrency {} must not exceed {CAP}",
        proc.peak.load(Ordering::Relaxed)
    );
    assert_eq!(proc.seen.load(Ordering::Relaxed), camera.processed_frames());
    assert_eq!(
        camera.processed_frames() + camera.dropped_frames(),
        TOTAL,
        "processed ({}) + dropped ({}) must equal {TOTAL}",
        camera.processed_frames(),
        camera.dropped_frames()
    );
    assert_eq!(
        handler_calls.load(Ordering::Relaxed),
        TOTAL,
        "preview frame handler must still receive every latest frame even when processor drops"
    );
}
