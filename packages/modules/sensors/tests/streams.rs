use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_sensors::*;
use nativeview_test_support::count_allocs;
use std::f64::consts::FRAC_PI_2;
use std::sync::{Arc, Mutex};

nativeview_test_support::install_counting_allocator!();

#[test]
fn unsupported_desktop_host_reports_zero_capabilities_and_unsupported() {
    let host = MemorySensors::unsupported();
    let caps = host.capabilities().expect("caps");
    assert!(!caps.accelerometer);
    assert!(!caps.gyroscope);
    assert!(!caps.magnetometer);
    assert!(!caps.attitude);
    assert!(!caps.pedometer);
    for kind in SensorKind::ALL {
        assert_eq!(host.availability(kind), Ok(SensorAvailability::Unsupported));
        assert_eq!(host.subscribe(kind, 20), Err(NvModStatus::Unsupported));
    }
}

#[test]
fn subscribe_interval_aggregation_raii_cleanup_and_permission_flow() {
    let host = Arc::new(MemorySensors::default());
    host.set_availability(SensorKind::Pedometer, SensorAvailability::PermissionRequired);
    assert_eq!(
        host.subscribe(SensorKind::Pedometer, 100),
        Err(NvModStatus::PermissionDenied)
    );

    let granted = Arc::new(Mutex::new(None));
    let granted_cb = granted.clone();
    let req_id = host
        .request_permission(
            SensorKind::Pedometer,
            Box::new(move |r| *granted_cb.lock().expect("lock") = Some(r)),
        )
        .expect("pending permission");
    assert!(req_id > 0);
    host.set_availability(SensorKind::Pedometer, SensorAvailability::Available);
    assert_eq!(
        *granted.lock().expect("lock"),
        Some(Ok(SensorAvailability::Available))
    );

    let slow = host
        .subscribe_guard(SensorKind::Accelerometer, 100)
        .expect("slow sub");
    let fast = host
        .subscribe_guard(SensorKind::Accelerometer, 10)
        .expect("fast sub");
    assert_eq!(host.active_count(SensorKind::Accelerometer), 2);
    assert_eq!(host.active_interval_ms(SensorKind::Accelerometer), Some(10));

    let samples = Arc::new(Mutex::new(Vec::new()));
    let samples_cb = samples.clone();
    host.on_vec3(move |id, kind, s| {
        samples_cb.lock().expect("lock").push((id, kind, s.z));
    });
    host.push_vec3(
        SensorKind::Accelerometer,
        Vec3Sample {
            x: 0.0,
            y: 0.0,
            z: STANDARD_GRAVITY_MPS2,
            timestamp_ns: 1_000,
        },
    );
    assert_eq!(samples.lock().expect("lock").len(), 2);

    drop(fast);
    assert_eq!(host.active_count(SensorKind::Accelerometer), 1);
    assert_eq!(host.active_interval_ms(SensorKind::Accelerometer), Some(100));

    slow.set_interval(50).expect("update interval");
    assert_eq!(host.active_interval_ms(SensorKind::Accelerometer), Some(50));

    drop(slow);
    assert_eq!(host.active_count(SensorKind::Accelerometer), 0);
    assert_eq!(host.active_interval_ms(SensorKind::Accelerometer), None);

    assert_eq!(
        host.subscribe(SensorKind::Gyroscope, MAX_INTERVAL_MS + 1),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(host.unsubscribe(0), Err(NvModStatus::InvalidArg));
    assert_eq!(host.unsubscribe(999), Err(NvModStatus::NotFound));
}

#[test]
fn quaternion_euler_rotation_slerp_and_low_pass_filter_math() {
    let euler = EulerAngles {
        roll_rad: 0.3,
        pitch_rad: -0.25,
        yaw_rad: 0.9,
    };
    let q = attitude_from_euler(euler, 100);
    let norm = (q.qx * q.qx + q.qy * q.qy + q.qz * q.qz + q.qw * q.qw).sqrt();
    assert!((norm - 1.0).abs() < 1e-9);

    let back = attitude_to_euler(q);
    assert!((back.roll_rad - euler.roll_rad).abs() < 1e-6);
    assert!((back.pitch_rad - euler.pitch_rad).abs() < 1e-6);
    assert!((back.yaw_rad - euler.yaw_rad).abs() < 1e-6);

    // 90° yaw rotation sends +X to +Y.
    let q90 = attitude_from_euler(
        EulerAngles {
            roll_rad: 0.0,
            pitch_rad: 0.0,
            yaw_rad: FRAC_PI_2,
        },
        200,
    );
    let rot = attitude_rotate_vec3(q90, [1.0, 0.0, 0.0]);
    assert!(rot[0].abs() < 1e-6);
    assert!((rot[1] - 1.0).abs() < 1e-6);
    assert!(rot[2].abs() < 1e-6);

    // Midpoint SLERP between identity and 90° yaw is 45° yaw.
    let id = attitude_from_euler(EulerAngles::default(), 0);
    let mid = attitude_slerp(id, q90, 0.5);
    assert!((attitude_to_euler(mid).yaw_rad - FRAC_PI_2 * 0.5).abs() < 1e-6);

    // Antipodal SLERP (dot < 0): negated quaternion represents the same pose and must take the shortest 45° arc.
    let neg_q90 = AttitudeSample {
        qx: -q90.qx,
        qy: -q90.qy,
        qz: -q90.qz,
        qw: -q90.qw,
        timestamp_ns: q90.timestamp_ns,
    };
    let anti_mid = attitude_slerp(id, neg_q90, 0.5);
    let anti_norm = (anti_mid.qx * anti_mid.qx
        + anti_mid.qy * anti_mid.qy
        + anti_mid.qz * anti_mid.qz
        + anti_mid.qw * anti_mid.qw)
        .sqrt();
    assert!((anti_norm - 1.0).abs() < 1e-9);
    assert!((attitude_to_euler(anti_mid).yaw_rad - FRAC_PI_2 * 0.5).abs() < 1e-6);

    // Zero and NaN quaternions normalize cleanly to identity without NaN.
    let safe = attitude_normalize(AttitudeSample::default());
    assert_eq!(safe.qw, 1.0);
    let nan_safe = attitude_normalize(AttitudeSample {
        qx: f64::NAN,
        qy: 0.0,
        qz: 0.0,
        qw: 1.0,
        timestamp_ns: 0,
    });
    assert_eq!(nan_safe.qw, 1.0);

    // Low-pass filter converges smoothly toward a step input.
    let mut lpf = LowPassFilter::new(0.25);
    let s0 = lpf.update(&Vec3Sample {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        timestamp_ns: 0,
    });
    assert_eq!(s0.x, 0.0);
    let s1 = lpf.update(&Vec3Sample {
        x: 4.0,
        y: 0.0,
        z: 0.0,
        timestamp_ns: 1,
    });
    assert!((s1.x - 1.0).abs() < 1e-9);
    assert!((vec3_magnitude(&s1) - 1.0).abs() < 1e-9);
}

#[test]
fn direct_capabilities_and_availability_allocate_zero_bytes() {
    let source = Arc::new(MemorySensors::default());
    let ops = box_sensors_host_ops(source);
    let client =
        DirectSensorsClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("client");
    // Warm up one call so steady-state dispatch is measured.
    assert!(client.capabilities().expect("warm caps").accelerometer);
    assert_eq!(
        client.availability(SensorKind::Attitude),
        Ok(SensorAvailability::Available)
    );
    let (_, allocs) = count_allocs(|| {
        for _ in 0..128 {
            let caps = std::hint::black_box(client.capabilities()).expect("caps");
            assert!(caps.accelerometer);
            assert_eq!(
                std::hint::black_box(client.availability(SensorKind::Attitude)),
                Ok(SensorAvailability::Available)
            );
        }
    });
    assert_eq!(allocs, 0);
}
