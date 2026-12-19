//! Zero-allocation steady-state verification for `nativeview-motion` Direct-FFI wire dispatch.

use nativeview_codec::{ByteReader, NvDecode, NvEncode, SliceWriter};
use nativeview_motion::direct::DirectMotionEngine;
use nativeview_motion::spec::wire::dispatch_motion_wire;
use nativeview_motion::spec::{
    DecaySpec, DragAxis, DragBounds, DragConfig, DragState, EasingCurve, MotionEvalSample,
    RubberBandSpec, SpringSpec, NV_MOD_MOTION_METHOD_DECAY_PROJECTED_DISTANCE,
    NV_MOD_MOTION_METHOD_DRAG_BEGIN, NV_MOD_MOTION_METHOD_DRAG_CONFIGURE,
    NV_MOD_MOTION_METHOD_DRAG_RELEASE, NV_MOD_MOTION_METHOD_DRAG_STEP,
    NV_MOD_MOTION_METHOD_DRAG_UPDATE, NV_MOD_MOTION_METHOD_EVAL_DECAY,
    NV_MOD_MOTION_METHOD_EVAL_EASING, NV_MOD_MOTION_METHOD_EVAL_RUBBER_BAND,
    NV_MOD_MOTION_METHOD_EVAL_SPRING, NV_MOD_MOTION_METHOD_HAS_ACTIVE,
    NV_MOD_MOTION_METHOD_SET_IMMEDIATE, NV_MOD_MOTION_METHOD_SPRING_FROM_DURATION_BOUNCE,
    NV_MOD_MOTION_METHOD_VALUE,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn motion_steady_state_wire_dispatch_is_zero_alloc() {
    let mut engine = DirectMotionEngine::new();
    let mut req_buf = [0u8; 512];

    let spring = SpringSpec {
        stiffness: 180.0,
        damping: 20.0,
        mass: 1.0,
        rest_displacement: 0.01,
        rest_velocity: 0.01,
    };
    let decay = DecaySpec {
        deceleration_per_ms: 0.998,
        stop_velocity_eps: 0.5,
        max_velocity: 20_000.0,
    };
    let rb = RubberBandSpec {
        c: 0.55,
        min_viewport: 200.0,
    };

    let (_, probe_allocs) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe_allocs > 0, "CountingAlloc positive control must observe allocations");

    // Warm up one named track & drag solver so steady-state updates allocate nothing.
    let init_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        "opacity".encode(&mut w).unwrap();
        0.5f32.encode(&mut w).unwrap();
        w.written().len()
    };
    dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_SET_IMMEDIATE, &req_buf[..init_len], |_| {})
        .unwrap();

    let cfg_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        DragConfig {
            axis: DragAxis::X,
            bounds: DragBounds {
                min_x: 0.0,
                max_x: 300.0,
                min_y: 0.0,
                max_y: 0.0,
            },
            elastic: Some(rb),
            elastic_viewport: 400.0,
            momentum: Some(decay),
            spring,
            snap_points_x: vec![0.0, 150.0, 300.0],
            snap_points_y: Vec::new(),
        }
        .encode(&mut w)
        .unwrap();
        0.0f32.encode(&mut w).unwrap();
        0.0f32.encode(&mut w).unwrap();
        w.written().len()
    };
    dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_DRAG_CONFIGURE, &req_buf[..cfg_len], |_| {})
        .unwrap();

    // 1. eval_spring: zero allocations
    let sp_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        spring.encode(&mut w).unwrap();
        0.0f32.encode(&mut w).unwrap();
        100.0f32.encode(&mut w).unwrap();
        0.0f32.encode(&mut w).unwrap();
        0.15f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut sample = MotionEvalSample::default();
    let (_, allocs_spring) = count_allocs(|| {
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_EVAL_SPRING, &req_buf[..sp_len], |reply| {
            let mut r = ByteReader::new(reply);
            sample = MotionEvalSample::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_spring, 0);
    assert!(sample.value > 0.0 && sample.velocity > 0.0);

    // 2. eval_easing (EXT-5 EasingCurve::CubicBezier): zero allocations
    let ease_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        EasingCurve::CubicBezier {
            x1: 0.42,
            y1: 0.0,
            x2: 0.58,
            y2: 1.0,
        }
        .encode(&mut w)
        .unwrap();
        0.5f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut eased = 0.0f32;
    let (_, allocs_ease) = count_allocs(|| {
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_EVAL_EASING, &req_buf[..ease_len], |reply| {
            let mut r = ByteReader::new(reply);
            eased = f32::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_ease, 0);
    assert!((eased - 0.5).abs() < 1e-3);

    // 3. eval_decay & decay_projected_distance: zero allocations
    let decay_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        decay.encode(&mut w).unwrap();
        0.0f32.encode(&mut w).unwrap();
        1000.0f32.encode(&mut w).unwrap();
        0.2f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let (_, allocs_decay) = count_allocs(|| {
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_EVAL_DECAY, &req_buf[..decay_len], |reply| {
            let mut r = ByteReader::new(reply);
            sample = MotionEvalSample::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_decay, 0);
    assert!(sample.value > 0.0);

    let proj_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        decay.encode(&mut w).unwrap();
        1000.0f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut dist = 0.0f32;
    let (_, allocs_proj) = count_allocs(|| {
        dispatch_motion_wire(
            &mut engine,
            NV_MOD_MOTION_METHOD_DECAY_PROJECTED_DISTANCE,
            &req_buf[..proj_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                dist = f32::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_proj, 0);
    assert!(dist > 400.0);

    // 4. eval_rubber_band & spring_from_duration_bounce: zero allocations
    let rb_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        rb.encode(&mut w).unwrap();
        100.0f32.encode(&mut w).unwrap();
        400.0f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut vis = 0.0f32;
    let (_, allocs_rb) = count_allocs(|| {
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_EVAL_RUBBER_BAND, &req_buf[..rb_len], |reply| {
            let mut r = ByteReader::new(reply);
            vis = f32::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_rb, 0);
    assert!(vis > 0.0 && vis < 100.0);

    let db_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        0.5f32.encode(&mut w).unwrap();
        0.25f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut derived = SpringSpec::default();
    let (_, allocs_db) = count_allocs(|| {
        dispatch_motion_wire(
            &mut engine,
            NV_MOD_MOTION_METHOD_SPRING_FROM_DURATION_BOUNCE,
            &req_buf[..db_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                derived = SpringSpec::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_db, 0);
    assert!(derived.stiffness > 0.0);

    // 5. value() & has_active(): zero allocations
    let mut got_val = None;
    let (_, allocs_val) = count_allocs(|| {
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_VALUE, b"opacity", |reply| {
            let mut r = ByteReader::new(reply);
            got_val = Option::<f32>::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_val, 0);
    assert_eq!(got_val, Some(0.5));

    let mut active = true;
    let (_, allocs_act) = count_allocs(|| {
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_HAS_ACTIVE, &[], |reply| {
            let mut r = ByteReader::new(reply);
            active = bool::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_act, 0);
    assert!(!active);

    // 6. Drag lifecycle (begin -> update -> release -> step): zero allocations
    let mut ds = DragState::default();
    let mut upd_buf = [0u8; 16];
    let upd_len = {
        let mut w = SliceWriter::new(&mut upd_buf);
        120.0f32.encode(&mut w).unwrap();
        0.0f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut rel_buf = [0u8; 16];
    let rel_len = {
        let mut w = SliceWriter::new(&mut rel_buf);
        600.0f32.encode(&mut w).unwrap();
        0.0f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut step_buf = [0u8; 16];
    let step_len = {
        let mut w = SliceWriter::new(&mut step_buf);
        0.016f32.encode(&mut w).unwrap();
        w.written().len()
    };
    let (_, allocs_drag) = count_allocs(|| {
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_DRAG_BEGIN, &[], |reply| {
            let mut r = ByteReader::new(reply);
            ds = DragState::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_DRAG_UPDATE, &upd_buf[..upd_len], |reply| {
            let mut r = ByteReader::new(reply);
            ds = DragState::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_DRAG_RELEASE, &rel_buf[..rel_len], |reply| {
            let mut r = ByteReader::new(reply);
            ds = DragState::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_DRAG_STEP, &step_buf[..step_len], |reply| {
            let mut r = ByteReader::new(reply);
            ds = DragState::decode(&mut r).unwrap();
            r.finish().unwrap();
        })
        .unwrap();
    });
    assert_eq!(allocs_drag, 0);
    assert!(!ds.dragging && ds.settling);
    assert_eq!(ds.target_x, 300.0);

    // 7. Malformed wire rejection
    assert!(
        dispatch_motion_wire(&mut engine, NV_MOD_MOTION_METHOD_EVAL_EASING, &[99], |_| unreachable!())
            .is_err()
    );
    assert!(dispatch_motion_wire(&mut engine, 9999, &[], |_| unreachable!()).is_err());
}
