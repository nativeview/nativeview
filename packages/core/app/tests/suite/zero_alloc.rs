//! `CountingAlloc` zero-allocation hot-path guards for `nativeview-app`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    BinWriter, EventBatchBuf, EventFlags, FrameId, HostServiceId, InteractionEvent, NodeId,
    NvHostEventBatchBuilder, SurfaceId, TimestampUs, NV_DIRECT_EVENT_FLAG_RETAINED,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_KEYBOARD_INSET_FLAG_VISIBLE, NV_TABLE_INTERACTION,
    SERVICE_WINDOW,
};
use nativeview_app::prelude::*;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{AppFrame, RuntimeApp};
use nativeview_interop::traits::reactive::use_trait;
use nativeview_interop::traits::{KeyboardInsets, SizeClass};
use nativeview_reactive::Signal;
use nativeview_tables::tables::Visual;
use nativeview_test_support::count_allocs;

#[test]
fn steady_state_host_props_lookup_and_frame_event_dispatch_are_zero_alloc() {
    let opacity_h = Rc::new(RefCell::new(None::<Signal<f32>>));
    let node_h = Rc::new(RefCell::new(None::<NodeRef>));
    let hits = Rc::new(RefCell::new(0u64));

    let oh = Rc::clone(&opacity_h);
    let nh = Rc::clone(&node_h);
    let hits_c = Rc::clone(&hits);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let opacity = Signal::new(1.0f32);
        let nref = use_node_ref();
        *oh.borrow_mut() = Some(opacity);
        *nh.borrow_mut() = Some(nref);

        Node::new()
            .node_ref(nref)
            .opacity(opacity)
            .on_pointer(InteractionEvent::PointerDown, move |_| {
                *hits_c.borrow_mut() += 1;
            })
    });

    // Seed HostProps once before measuring steady state.
    let mut w = BinWriter::new();
    w.map(|m| {
        m.key("count").i64(42);
        m.key("ratio").f64(0.75);
        m.key("active").bool(true);
        m.key("title").str("steady");
    });
    let props_bytes = w.finish().expect("encode props");
    assert!(app.set_props_binary(&props_bytes).expect("apply props"));

    // Mount Frame 1 and warm Frame 2 + event dispatch.
    assert!(matches!(app.frame(FrameId(1)), AppFrame::Direct { .. }));
    let opacity_sig = opacity_h.borrow().expect("opacity");
    let leaf = app
        .surface()
        .run_in_runtime(|| node_h.borrow().expect("nref").get())
        .expect("mounted node");

    app.surface().run_in_runtime(|| opacity_sig.set(0.8));
    assert!(matches!(app.frame(FrameId(2)), AppFrame::Direct { .. }));
    assert!(matches!(app.frame(FrameId(3)), AppFrame::Clean));

    let mut ptr_batch = EventBatchBuf::with_capacity(1, 0);
    ptr_batch.push_table_event(nativeview_abi::TableEventInput { table: NV_TABLE_INTERACTION, surface: SurfaceId::ROOT, node: leaf, timestamp: TimestampUs(1), flags: EventFlags::EMPTY, payload: [10.0f32.to_bits(), 20.0f32.to_bits(), 0, 0, 0, 0] }, InteractionEvent::PointerDown.event_id(), &[]);
    assert!(app.dispatch_events(ptr_batch.as_validated()));
    *hits.borrow_mut() = 0;

    // 1. Steady-state HostProps lookups + identical binary update: strictly 0 allocations!
    let (sum, props_allocs) = count_allocs(|| {
        let props = app.host_props();
        let c = props.get_i64("count").unwrap_or(0);
        let r = props.get_f64("ratio").unwrap_or(0.0);
        let a = props.get_bool("active").unwrap_or(false);
        let s_len = props.get_str_with("title", str::len).unwrap_or(0);
        let rev = props.revision();
        let map_len = props.len();
        let unchanged = app.set_props_binary(&props_bytes).unwrap_or(true);
        assert!(!unchanged);
        c + (r as i64) + i64::from(a) + (s_len as i64) + (rev as i64) + (map_len as i64)
    });
    assert_eq!(props_allocs, 0, "steady-state HostProps lookup must allocate 0 bytes");
    assert!(sum > 0);

    // 2. Steady-state clean frame + scalar dirty frame + pointer dispatch: strictly 0 allocations!
    let ((), frame_allocs) = count_allocs(|| {
        assert!(matches!(app.frame(FrameId(4)), AppFrame::Clean));
        assert!(app.dispatch_events(ptr_batch.as_validated()));
        app.surface().run_in_runtime(|| opacity_sig.set(0.4));
        assert!(matches!(app.frame(FrameId(5)), AppFrame::Direct { .. }));
    });
    assert_eq!(
        frame_allocs, 0,
        "steady-state ReactiveRuntimeApp::frame() and dispatch_events() must allocate 0 bytes"
    );
    assert_eq!(*hits.borrow(), 1);
    assert!((app.surface().store().row::<Visual>(leaf).opacity() - 0.4).abs() < 1e-6);
}

#[test]
fn steady_state_live_effects_direct_events_async_poll_and_emitter_are_zero_alloc() {
    let svc = HostServiceId(0x0077);
    let prop_seen = Rc::new(Cell::new(0i64));
    let kb_seen = Rc::new(Cell::new(0.0f32));
    let retained_seen = Rc::new(Cell::new(0u64));
    let session_seen = Rc::new(Cell::new(0u64));

    let ps = Rc::clone(&prop_seen);
    let ks = Rc::clone(&kb_seen);
    let rs = Rc::clone(&retained_seen);
    let ss = Rc::clone(&session_seen);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let props = use_host_props();
        let session = LocalSignal::new(Some(7u32));

        // (a) Live effect reading HostProps.
        create_effect(move || {
            ps.set(props.get_i64("count").unwrap_or(0));
        });

        // (b) Live effect subscribing to KeyboardInsets trait.
        create_effect(move || {
            ks.set(use_trait::<KeyboardInsets>().height);
        });

        // (c) Retained direct event + reactive session direct event.
        use_direct_event(svc, 1, move |payload| {
            rs.set(rs.get() + u64::from(payload[0]));
        });
        use_direct_session_event(svc, 2, session, move |payload| {
            ss.set(ss.get() + payload.len() as u64);
        });

        Node::new()
    });

    // Build two equal-size binary prop maps for changed-in-place updates.
    let mut w1 = BinWriter::new();
    w1.map(|m| {
        m.key("count").i64(10);
    });
    let props_a = w1.finish().expect("props_a");
    let mut w2 = BinWriter::new();
    w2.map(|m| {
        m.key("count").i64(25);
    });
    let props_b = w2.finish().expect("props_b");
    assert_eq!(props_a.len(), props_b.len());

    assert!(app.set_props_binary(&props_a).expect("seed props"));
    let _ = app.frame(FrameId(1));
    assert_eq!(prop_seen.get(), 10);

    // Warm (b): KeyboardInsets batches.
    let mut batch_a = NvHostEventBatchBuilder::new();
    let mut kb_a = [0u8; 8];
    kb_a[0..4].copy_from_slice(&280.0f32.to_le_bytes());
    kb_a[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    batch_a
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &kb_a)
        .expect("kb_a");

    let mut batch_b = NvHostEventBatchBuilder::new();
    let mut kb_b = [0u8; 8];
    kb_b[0..4].copy_from_slice(&300.0f32.to_le_bytes());
    kb_b[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    batch_b
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &kb_b)
        .expect("kb_b");

    assert!(app.dispatch_host_events(batch_a.as_bytes()));
    let _ = app.frame(FrameId(2));
    assert!((kb_seen.get() - 280.0).abs() < 1e-4);

    // Warm (c): Retained direct event buffer + session event.
    let retained_a = [1u8, 2, 3, 4];
    let retained_b = [9u8, 2, 3, 4];
    let mut sess_payload = [0u8; 8];
    sess_payload[0..4].copy_from_slice(&7u32.to_le_bytes());
    sess_payload[4..8].copy_from_slice(b"ping");
    assert!(app.dispatch_direct_event(svc, 1, NV_DIRECT_EVENT_FLAG_RETAINED, &retained_a));
    assert!(app.dispatch_direct_event(svc, 2, 0, &sess_payload));
    retained_seen.set(0);
    session_seen.set(0);

    // Warm (d): Idle poll_async_work().
    assert!(!app.poll_async_work());

    // Warm (e): Both swapped EventBatchBuf buffers inside HostEventEmitter + emitted_drain.
    let emitter = app.event_emitter().clone();
    for _ in 0..2 {
        emitter.emit_custom(NodeId::ROOT, "tick", b"1234");
        let drained = app.drain_emitted_events().expect("warm drain");
        assert_eq!(drained.len(), 1);
    }

    // (a) Changed equal-size HostProps + live effect + frame: 0 allocs.
    let ((), allocs_a) = count_allocs(|| {
        assert!(app.set_props_binary(&props_b).expect("set props_b"));
        let _ = app.frame(FrameId(3));
    });
    assert_eq!(
        allocs_a, 0,
        "(a) changed equal-size HostProps + live effect + frame must allocate 0 bytes"
    );
    assert_eq!(prop_seen.get(), 25);

    // (b) dispatch_host_events with mounted KeyboardInsets subscriber + frame: 0 allocs.
    let ((), allocs_b) = count_allocs(|| {
        assert!(app.dispatch_host_events(batch_b.as_bytes()));
        let _ = app.frame(FrameId(4));
    });
    assert_eq!(
        allocs_b, 0,
        "(b) dispatch_host_events + KeyboardInsets subscriber + frame must allocate 0 bytes"
    );
    assert!((kb_seen.get() - 300.0).abs() < 1e-4);

    // (c) Steady-state RETAINED update + use_direct_session_event: 0 allocs.
    let ((), allocs_c) = count_allocs(|| {
        assert!(app.dispatch_direct_event(svc, 1, NV_DIRECT_EVENT_FLAG_RETAINED, &retained_b));
        assert!(app.dispatch_direct_event(svc, 2, 0, &sess_payload));
    });
    assert_eq!(
        allocs_c, 0,
        "(c) steady-state retained direct event + use_direct_session_event must allocate 0 bytes"
    );
    assert_eq!(retained_seen.get(), 9);
    assert_eq!(session_seen.get(), 8);

    // (d) Idle poll_async_work(): 0 allocs.
    let (ready, allocs_d) = count_allocs(|| app.poll_async_work());
    assert!(!ready);
    assert_eq!(allocs_d, 0, "(d) idle poll_async_work() must allocate 0 bytes");

    // (e) Steady-state HostEventEmitter::emit_custom + drain_emitted_events: 0 allocs.
    let (drained_len, allocs_e) = count_allocs(|| {
        emitter.emit_custom(NodeId::ROOT, "tick", b"5678");
        app.drain_emitted_events().expect("drain").len()
    });
    assert_eq!(drained_len, 1);
    assert_eq!(
        allocs_e, 0,
        "(e) steady-state emit_custom + drain_emitted_events must allocate 0 bytes"
    );
}

#[test]
fn steady_state_root_viewport_layout_dispatch_is_zero_alloc() {
    let sc_seen = Rc::new(Cell::new(SizeClass::Compact));
    let runs = Rc::new(Cell::new(0u32));
    let sc_c = Rc::clone(&sc_seen);
    let runs_c = Rc::clone(&runs);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        create_effect(move || {
            sc_c.set(use_trait::<SizeClass>());
            runs_c.set(runs_c.get() + 1);
        });
        Node::new()
    });

    let layout_batch = |w: f32, h: f32| {
        let mut b = EventBatchBuf::with_capacity(1, 0);
        b.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), x: 0.0, y: 0.0, width: w, height: h });
        b
    };

    let wide = layout_batch(1280.0, 840.0);
    let wide_1px = layout_batch(1281.0, 840.0);
    let narrow = layout_batch(390.0, 844.0);

    // Warm mount + initial viewport + one full transition so effect/runtime storage is steady.
    let _ = app.dispatch_events(wide.as_validated());
    let _ = app.frame(FrameId(1));
    assert!(app.dispatch_events(narrow.as_validated()));
    let _ = app.frame(FrameId(2));
    assert!(app.dispatch_events(wide.as_validated()));
    let _ = app.frame(FrameId(3));
    assert_eq!(sc_seen.get(), SizeClass::Expanded);
    let baseline_runs = runs.get();

    // 1px drag inside Expanded: returns false, does not re-run SizeClass effect, 0 allocs.
    let (changed_same, allocs_same) = count_allocs(|| app.dispatch_events(wide_1px.as_validated()));
    assert!(!changed_same);
    assert_eq!(runs.get(), baseline_runs);
    assert_eq!(allocs_same, 0, "1px same-SizeClass root layout dispatch must allocate 0 bytes");

    // Breakpoint crossing Expanded -> Compact -> Expanded + frame(): strictly 0 allocs.
    let ((), allocs_cross) = count_allocs(|| {
        assert!(app.dispatch_events(narrow.as_validated()));
        let _ = app.frame(FrameId(4));
        assert_eq!(sc_seen.get(), SizeClass::Compact);
        assert!(app.dispatch_events(wide.as_validated()));
        let _ = app.frame(FrameId(5));
        assert_eq!(sc_seen.get(), SizeClass::Expanded);
    });
    assert_eq!(runs.get(), baseline_runs + 2);
    assert_eq!(allocs_cross, 0, "breakpoint-crossing root layout dispatch + frame must allocate 0 bytes");
}
