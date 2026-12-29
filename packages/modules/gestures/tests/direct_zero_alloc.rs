//! Zero-allocation steady-state wire dispatch & round-trip verification for headless `nativeview-gestures`.

use nativeview_codec::{ByteReader, ByteSink, ByteWriter, NvDecode, NvEncode, SliceWriter};
use nativeview_gestures::direct::DirectGesturesEngine;
use nativeview_gestures::spec::wire::dispatch_gestures_wire;
use nativeview_gestures::spec::{
    Composition, FrameDemand, GestureArenaHandle, GestureCommandAction, GestureOutcome,
    GesturePhase, GestureRecognizerState, GestureRelation, GestureSettings, GestureSpecNode,
    GestureStepResult, LongPressConfig, ManualConfig, OffsetRange, PanConfig, PointerFilter,
    PointerInput, PointerKind, PointerPhase, RelationKind, TapConfig, TrackpadInput, TrackpadKind,
    TrackpadPhase, TreePriority, NV_MOD_GESTURES_METHOD_ADD_TARGET,
    NV_MOD_GESTURES_METHOD_CREATE_ARENA, NV_MOD_GESTURES_METHOD_DEMAND,
    NV_MOD_GESTURES_METHOD_DESTROY_ARENA, NV_MOD_GESTURES_METHOD_IS_IDLE,
    NV_MOD_GESTURES_METHOD_LIVE_ARENA_COUNT, NV_MOD_GESTURES_METHOD_ON_POINTER,
    NV_MOD_GESTURES_METHOD_ON_TRACKPAD, NV_MOD_GESTURES_METHOD_SEND_COMMAND,
    NV_MOD_GESTURES_METHOD_SET_SETTINGS, NV_MOD_GESTURES_METHOD_SET_VIEWPORT,
    NV_MOD_GESTURES_METHOD_STATE_OF, NV_MOD_GESTURES_METHOD_TICK,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn default_filter() -> PointerFilter {
    PointerFilter {
        pointer_kinds_mask: 7,
        button_mask: 1,
        min_pointers: 1,
        max_pointers: 10,
    }
}

fn call_wire<T: NvDecode>(engine: &mut DirectGesturesEngine, method: u32, req: &[u8]) -> T {
    let mut out = None;
    dispatch_gestures_wire(engine, method, req, |reply| {
        let mut r = ByteReader::new(reply);
        out = Some(T::decode(&mut r).expect("decode reply"));
        r.finish().expect("reply fully consumed");
    })
    .expect("wire call");
    out.expect("reply payload")
}

fn call_wire_void(engine: &mut DirectGesturesEngine, method: u32, req: &[u8]) {
    dispatch_gestures_wire(engine, method, req, |reply| {
        assert!(reply.is_empty());
    })
    .expect("void wire call");
}

#[test]
fn steady_state_arena_queries_and_no_event_pointer_samples_allocate_zero_bytes() {
    let mut engine = DirectGesturesEngine::new();

    // Positive control: prove CountingAlloc observes real allocations.
    let (_, probe_allocs) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe_allocs > 0, "CountingAlloc positive control must observe allocations");

    // Create an arena with a horizontal pan target.
    let mut w = ByteWriter::new();
    w.put_f32(800.0).unwrap();
    w.put_f32(600.0).unwrap();
    let arena: GestureArenaHandle =
        call_wire(&mut engine, NV_MOD_GESTURES_METHOD_CREATE_ARENA, w.as_slice());

    let mut w_add = ByteWriter::new();
    arena.encode(&mut w_add).unwrap();
    Option::<u32>::None.encode(&mut w_add).unwrap();
    TreePriority::Default.encode(&mut w_add).unwrap();
    GestureSpecNode::Pan {
        config: PanConfig {
            min_distance_dp: 0.0,
            active_offset_x: Some(OffsetRange { min: -20.0, max: 20.0 }),
            active_offset_y: None,
            fail_offset_x: None,
            fail_offset_y: Some(OffsetRange { min: -20.0, max: 20.0 }),
            activate_after_long_press_ms: None,
            manual_activation: false,
            filter: default_filter(),
        },
        handle_id: 0,
        relations: Vec::new(),
    }
    .encode(&mut w_add)
    .unwrap();
    let target: u32 = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ADD_TARGET, w_add.as_slice());

    // Pre-encode stack requests for steady-state queries and no-event pointer move.
    let mut req_idle = [0u8; 32];
    let len_idle = {
        let mut sw = SliceWriter::new(&mut req_idle);
        arena.encode(&mut sw).unwrap();
        sw.written().len()
    };

    let mut req_state = [0u8; 32];
    let len_state = {
        let mut sw = SliceWriter::new(&mut req_state);
        arena.encode(&mut sw).unwrap();
        sw.put_u32(target).unwrap();
        sw.put_u32(0).unwrap();
        sw.written().len()
    };

    let mut req_demand = [0u8; 32];
    let len_demand = {
        let mut sw = SliceWriter::new(&mut req_demand);
        arena.encode(&mut sw).unwrap();
        sw.put_u64(100).unwrap();
        sw.written().len()
    };

    let mut req_vp = [0u8; 32];
    let len_vp = {
        let mut sw = SliceWriter::new(&mut req_vp);
        arena.encode(&mut sw).unwrap();
        sw.put_f32(1024.0).unwrap();
        sw.put_f32(768.0).unwrap();
        sw.written().len()
    };

    let mut req_settings = [0u8; 64];
    let len_settings = {
        let mut sw = SliceWriter::new(&mut req_settings);
        arena.encode(&mut sw).unwrap();
        GestureSettings {
            touch_slop_dp: 8.0,
            mouse_drag_slop_px: 4.0,
            long_press_ms: 500,
            double_tap_ms: 300,
            min_fling_dp_s: 300.0,
            max_pointers: 10,
        }
        .encode(&mut sw)
        .unwrap();
        sw.written().len()
    };

    // Pre-encode a no-hit pointer move (emits 0 outcomes, 0 takeovers -> 0 heap allocs).
    let mut req_noop_ptr = [0u8; 128];
    let len_noop_ptr = {
        let mut sw = SliceWriter::new(&mut req_noop_ptr);
        arena.encode(&mut sw).unwrap();
        PointerInput {
            pointer_kind: PointerKind::Touch,
            pointer_id: 99,
            phase: PointerPhase::Move,
            button: 0,
            buttons: 1,
            x: 10.0,
            y: 10.0,
            primary: true,
            modifiers_mask: 0,
            timestamp_us: 16_000,
            hit_target: None,
            scroll_pending: false,
        }
        .encode(&mut sw)
        .unwrap();
        sw.written().len()
    };

    // Warm up thread-local reply scratch buffer once before measuring steady state.
    let _: GestureStepResult = call_wire(
        &mut engine,
        NV_MOD_GESTURES_METHOD_ON_POINTER,
        &req_noop_ptr[..len_noop_ptr],
    );

    // Steady-state zero-alloc loop across 32 iterations.
    let mut is_idle = false;
    let mut st = GestureRecognizerState::Active;
    let mut dem = FrameDemand::NextFrame;
    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            is_idle = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_IS_IDLE, &req_idle[..len_idle]);
            st = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_STATE_OF, &req_state[..len_state]);
            dem = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_DEMAND, &req_demand[..len_demand]);
            call_wire_void(&mut engine, NV_MOD_GESTURES_METHOD_SET_VIEWPORT, &req_vp[..len_vp]);
            call_wire_void(
                &mut engine,
                NV_MOD_GESTURES_METHOD_SET_SETTINGS,
                &req_settings[..len_settings],
            );
            let step: GestureStepResult = call_wire(
                &mut engine,
                NV_MOD_GESTURES_METHOD_ON_POINTER,
                &req_noop_ptr[..len_noop_ptr],
            );
            assert!(step.outcomes.is_empty());
        }
    });
    assert_eq!(allocs, 0, "steady-state arena queries and no-event pointer samples must allocate 0 bytes");
    assert!(is_idle);
    assert_eq!(st, GestureRecognizerState::Undetermined);
    assert!(matches!(dem, FrameDemand::Idle));

    // Destroy arena cleanly.
    call_wire_void(&mut engine, NV_MOD_GESTURES_METHOD_DESTROY_ARENA, &req_idle[..len_idle]);
    let live: u32 = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_LIVE_ARENA_COUNT, &[]);
    assert_eq!(live, 0);
}

#[test]
fn wire_dispatch_exercises_composition_long_press_pan_trackpad_and_manual_commands() {
    let mut engine = DirectGesturesEngine::new();

    let mut w = ByteWriter::new();
    w.put_f32(800.0).unwrap();
    w.put_f32(600.0).unwrap();
    let arena: GestureArenaHandle =
        call_wire(&mut engine, NV_MOD_GESTURES_METHOD_CREATE_ARENA, w.as_slice());

    // 1. Exclusive double-tap vs single-tap on target 1.
    let mut w_t1 = ByteWriter::new();
    arena.encode(&mut w_t1).unwrap();
    Option::<u32>::None.encode(&mut w_t1).unwrap();
    TreePriority::Default.encode(&mut w_t1).unwrap();
    GestureSpecNode::Group {
        composition: Composition::Exclusive,
        children: vec![
            GestureSpecNode::Tap {
                config: TapConfig {
                    count: 2,
                    max_duration_ms: 0,
                    max_delay_ms: 250,
                    max_distance_dp: 0.0,
                    max_spacing_dp: 0.0,
                    filter: default_filter(),
                },
                handle_id: 10,
                relations: Vec::new(),
            },
            GestureSpecNode::Tap {
                config: TapConfig {
                    count: 1,
                    max_duration_ms: 0,
                    max_delay_ms: 0,
                    max_distance_dp: 0.0,
                    max_spacing_dp: 0.0,
                    filter: default_filter(),
                },
                handle_id: 11,
                relations: Vec::new(),
            },
        ],
        handle_id: 0,
        relations: Vec::new(),
    }
    .encode(&mut w_t1)
    .unwrap();
    let t_taps: u32 = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ADD_TARGET, w_t1.as_slice());

    // Tap twice quickly -> slot 0 (double tap) ends!
    for &(phase, ms) in &[
        (PointerPhase::Down, 10u64),
        (PointerPhase::Up, 40),
        (PointerPhase::Down, 100),
        (PointerPhase::Up, 130),
    ] {
        let mut wp = ByteWriter::new();
        arena.encode(&mut wp).unwrap();
        PointerInput {
            pointer_kind: PointerKind::Touch,
            pointer_id: 1,
            phase,
            button: 0,
            buttons: u32::from(matches!(phase, PointerPhase::Down)),
            x: 100.0,
            y: 100.0,
            primary: true,
            modifiers_mask: 0,
            timestamp_us: ms * 1_000,
            hit_target: Some(t_taps),
            scroll_pending: false,
        }
        .encode(&mut wp)
        .unwrap();
        let step: GestureStepResult =
            call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ON_POINTER, wp.as_slice());
        if ms == 130 {
            assert!(
                step.outcomes.iter().any(|o| matches!(
                    o,
                    GestureOutcome::Tap { target, slot: 0, phase: GesturePhase::End, tap_count: 2, .. }
                    if *target == t_taps
                )),
                "expected double-tap End outcome, got {:?}",
                step.outcomes
            );
        }
    }

    // 2. Long press via deadline tick + pan on target 2.
    let mut w_t2 = ByteWriter::new();
    arena.encode(&mut w_t2).unwrap();
    Option::<u32>::None.encode(&mut w_t2).unwrap();
    TreePriority::Default.encode(&mut w_t2).unwrap();
    GestureSpecNode::LongPress {
        config: LongPressConfig {
            min_duration_ms: 400,
            max_distance_dp: 10.0,
            filter: default_filter(),
        },
        handle_id: 20,
        relations: vec![GestureRelation {
            kind: RelationKind::SimultaneousWith,
            target_handle_id: 10,
        }],
    }
    .encode(&mut w_t2)
    .unwrap();
    let t_lp: u32 = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ADD_TARGET, w_t2.as_slice());

    let mut w_down = ByteWriter::new();
    arena.encode(&mut w_down).unwrap();
    PointerInput {
        pointer_kind: PointerKind::Touch,
        pointer_id: 2,
        phase: PointerPhase::Down,
        button: 0,
        buttons: 1,
        x: 200.0,
        y: 200.0,
        primary: true,
        modifiers_mask: 0,
        timestamp_us: 1_000_000,
        hit_target: Some(t_lp),
        scroll_pending: false,
    }
    .encode(&mut w_down)
    .unwrap();
    let down_step: GestureStepResult =
        call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ON_POINTER, w_down.as_slice());
    assert!(
        matches!(down_step.next_demand, FrameDemand::AfterMs { .. } | FrameDemand::NextFrame),
        "long press must schedule deadline, got {:?}",
        down_step.next_demand
    );

    // Tick at t=1000ms (anchors frame clock) then t=1450ms (past 400ms threshold).
    let mut w_tk1 = ByteWriter::new();
    arena.encode(&mut w_tk1).unwrap();
    w_tk1.put_u64(1000).unwrap();
    let _: GestureStepResult = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_TICK, w_tk1.as_slice());

    let mut w_tk2 = ByteWriter::new();
    arena.encode(&mut w_tk2).unwrap();
    w_tk2.put_u64(1450).unwrap();
    let lp_step: GestureStepResult =
        call_wire(&mut engine, NV_MOD_GESTURES_METHOD_TICK, w_tk2.as_slice());
    assert!(
        lp_step.outcomes.iter().any(|o| matches!(
            o,
            GestureOutcome::LongPress { target, phase: GesturePhase::Active, .. } if *target == t_lp
        )),
        "expected LongPress Active on tick, got {:?}",
        lp_step.outcomes
    );

    // Release pointer 2
    let mut w_up = ByteWriter::new();
    arena.encode(&mut w_up).unwrap();
    PointerInput {
        pointer_kind: PointerKind::Touch,
        pointer_id: 2,
        phase: PointerPhase::Up,
        button: 0,
        buttons: 0,
        x: 200.0,
        y: 200.0,
        primary: true,
        modifiers_mask: 0,
        timestamp_us: 1_500_000,
        hit_target: Some(t_lp),
        scroll_pending: false,
    }
    .encode(&mut w_up)
    .unwrap();
    let _: GestureStepResult = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ON_POINTER, w_up.as_slice());

    // 3. Manual recognizer driven by send_command
    let mut w_t3 = ByteWriter::new();
    arena.encode(&mut w_t3).unwrap();
    Option::<u32>::None.encode(&mut w_t3).unwrap();
    TreePriority::Default.encode(&mut w_t3).unwrap();
    GestureSpecNode::Manual {
        config: ManualConfig { filter: default_filter() },
        handle_id: 30,
        relations: Vec::new(),
    }
    .encode(&mut w_t3)
    .unwrap();
    let t_man: u32 = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ADD_TARGET, w_t3.as_slice());

    let mut w_md = ByteWriter::new();
    arena.encode(&mut w_md).unwrap();
    PointerInput {
        pointer_kind: PointerKind::Touch,
        pointer_id: 3,
        phase: PointerPhase::Down,
        button: 0,
        buttons: 1,
        x: 50.0,
        y: 50.0,
        primary: true,
        modifiers_mask: 0,
        timestamp_us: 2_000_000,
        hit_target: Some(t_man),
        scroll_pending: false,
    }
    .encode(&mut w_md)
    .unwrap();
    let _: GestureStepResult = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ON_POINTER, w_md.as_slice());

    let mut w_cmd = ByteWriter::new();
    arena.encode(&mut w_cmd).unwrap();
    w_cmd.put_u32(t_man).unwrap();
    w_cmd.put_u32(0).unwrap();
    GestureCommandAction::Activate.encode(&mut w_cmd).unwrap();
    let cmd_step: GestureStepResult =
        call_wire(&mut engine, NV_MOD_GESTURES_METHOD_SEND_COMMAND, w_cmd.as_slice());
    assert!(cmd_step.outcomes.iter().any(|o| matches!(
        o,
        GestureOutcome::StateChange { target, to_phase: GesturePhase::Active, handle_id: 30, .. }
        if *target == t_man
    )));

    // 4. Trackpad magnify on pinch target
    let mut w_t4 = ByteWriter::new();
    arena.encode(&mut w_t4).unwrap();
    Option::<u32>::None.encode(&mut w_t4).unwrap();
    TreePriority::Default.encode(&mut w_t4).unwrap();
    GestureSpecNode::Pinch {
        config: nativeview_gestures::spec::PinchConfig {
            min_span_dp: 8.0,
            scale_slop: 0.04,
            allow_trackpad: true,
        },
        handle_id: 0,
        relations: Vec::new(),
    }
    .encode(&mut w_t4)
    .unwrap();
    let t_pinch: u32 = call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ADD_TARGET, w_t4.as_slice());

    for &(phase, delta, ms) in &[
        (TrackpadPhase::Began, 1.0f32, 3000u64),
        (TrackpadPhase::Changed, 1.25f32, 3016),
        (TrackpadPhase::Ended, 1.0f32, 3032),
    ] {
        let mut wt = ByteWriter::new();
        arena.encode(&mut wt).unwrap();
        TrackpadInput {
            kind: TrackpadKind::Magnify,
            phase,
            x: 300.0,
            y: 300.0,
            delta,
            modifiers_mask: 0,
            timestamp_us: ms * 1_000,
            hit_target: Some(t_pinch),
        }
        .encode(&mut wt)
        .unwrap();
        let tp_step: GestureStepResult =
            call_wire(&mut engine, NV_MOD_GESTURES_METHOD_ON_TRACKPAD, wt.as_slice());
        if ms == 3016 {
            assert!(tp_step.outcomes.iter().any(|o| matches!(
                o,
                GestureOutcome::Pinch { target, scale, .. } if *target == t_pinch && *scale > 1.1
            )));
        }
    }

    // 5. Destroy & stale-handle rejection
    let mut w_del = ByteWriter::new();
    arena.encode(&mut w_del).unwrap();
    call_wire_void(&mut engine, NV_MOD_GESTURES_METHOD_DESTROY_ARENA, w_del.as_slice());
    assert!(dispatch_gestures_wire(&mut engine, NV_MOD_GESTURES_METHOD_IS_IDLE, w_del.as_slice(), |_| unreachable!()).is_err());
    assert!(dispatch_gestures_wire(&mut engine, 9999, &[], |_| unreachable!()).is_err());
}
