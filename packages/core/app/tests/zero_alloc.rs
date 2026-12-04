//! `CountingAlloc` zero-allocation hot-path guards for `nativeview-app`.

nativeview_test_support::install_counting_allocator!();

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    BinWriter, EventBatchBuf, EventFlags, FrameId, HostServiceId, InteractionEvent,
    NvHostEventBatchBuilder, SurfaceId, TimestampUs, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_KEYBOARD_INSET_FLAG_VISIBLE, NV_TABLE_INTERACTION, SERVICE_WINDOW,
};
use nativeview_app::prelude::*;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{AppFrame, RuntimeApp};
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
    ptr_batch.push_table_event(
        NV_TABLE_INTERACTION,
        SurfaceId::ROOT,
        leaf,
        TimestampUs(1),
        InteractionEvent::PointerDown.event_id(),
        EventFlags::EMPTY,
        [10.0f32.to_bits(), 20.0f32.to_bits(), 0, 0, 0, 0],
        &[],
    );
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
fn steady_state_direct_event_bus_and_window_insets_are_zero_alloc() {
    let svc = HostServiceId(0x0077);
    let count = Rc::new(RefCell::new(0u64));
    let cc = Rc::clone(&count);

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
        use_direct_event(svc, 1, move |payload| {
            *cc.borrow_mut() += payload.len() as u64;
        });
        Node::new()
    });
    let _ = app.frame(FrameId(1));

    // Warm up one direct event and one window inset batch.
    let payload = [1u8, 2, 3, 4];
    assert!(app.dispatch_direct_event(svc, 1, 0, &payload));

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
    *count.borrow_mut() = 0;

    let ((), allocs) = count_allocs(|| {
        assert!(app.dispatch_direct_event(svc, 1, 0, &payload));
        assert!(app.dispatch_host_events(batch_b.as_bytes()));
    });
    assert_eq!(
        allocs, 0,
        "steady-state DirectEventBus dispatch and SERVICE_WINDOW inset update must allocate 0 bytes"
    );
    assert_eq!(*count.borrow(), 4);
}
