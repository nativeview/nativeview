//! Deep tests for `ScrollEvent::Snap` + zero-allocation `HapticTrigger::Snap` firing:
//! 1. `dispatch_haptic_event` zero-alloc (`CountingAlloc == 0`), disabled-subtree silence, and
//!    strict trigger isolation (only `HapticTrigger::Snap` fires on `ScrollEvent::Snap`).
//! 2. End-to-end `SurfaceRuntime` + `PooledScrollPhysics(PageSnap)` + `install_haptics_runtime`:
//!    flinging a horizontal paging carousel settles to page 1 and fires BOTH `on_scroll_snap`
//!    AND `HapticTrigger::Snap`, including when a node sets `HapticTrigger::Snap` with zero app
//!    `ScrollEvent::Snap` listener.
//! 3. `ReactiveSurface` + `view!` (`Node(haptic_snap: ..., on_scroll_snap: ...)`): auto-subscribes
//!    `Scroll::LISTENERS` to `ScrollEvent::Snap` and fires `ViewHapticInterceptor` with 0 allocs.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, NodeId, NvDirectHostEnv,
    NvModStatus, ScrollEvent, SurfaceId, SurfaceToken, TimestampUs, ValidatedEvents,
    NV_DIRECT_ABI_VERSION, NV_POINTER_TYPE_TOUCH,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{AppFrame, RuntimeApp, Viewport};
use nativeview_haptics::{
    box_haptics_host_ops, dispatch_haptic_event, install_haptics_runtime, pack_haptic_trigger,
    Haptic, HapticStyle, HapticTrigger, HapticsBackend, ImpactStyle, InteractionHaptic,
    MemoryHaptics, NodeHapticExt, NotificationHaptic, PressHaptic, RecordedHaptic,
    NV_MOD_HAPTICS_SCHEMA_HASH, NV_MOD_HAPTICS_SERVICE_ID,
};
use nativeview_physics::DecaySpec;
use nativeview_scroll_physics::{
    ComposedScrollBehavior, ExponentialDecayFling, PageSnap, PooledScrollPhysics, SpringReturn,
};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{FlexDirection, Interaction, Layout, Scroll, ScrollAxes};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};
use nativeview_view::{table_effect, view, Node, ReactiveSurface, ScrollProps};
use nv_runtime::RuntimeBuilder;

nativeview_test_support::install_counting_allocator!();

#[derive(Default)]
struct CountingNoAllocHaptics {
    plays: AtomicUsize,
}

impl HapticsBackend for CountingNoAllocHaptics {
    fn impact(&self, _: ImpactStyle) -> Result<(), NvModStatus> {
        self.plays.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn notification(&self, _: NotificationHaptic) -> Result<(), NvModStatus> {
        self.plays.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn selection(&self) -> Result<(), NvModStatus> {
        self.plays.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn interaction(&self, _: InteractionHaptic) -> Result<(), NvModStatus> {
        self.plays.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn prepare(&self, _: HapticStyle) -> Result<(), NvModStatus> {
        Ok(())
    }
}

struct CarouselApp {
    store: NodeStore,
    changes: ChangeSet,
    built: bool,
    with_snap_listener: bool,
    scroller: Arc<Mutex<NodeId>>,
    snap_events: Arc<Mutex<Vec<(NodeId, f32, f32)>>>,
}

impl RuntimeApp for CarouselApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.built {
            self.built = true;
            let mut tx = self.store.tx();
            let sc = tx.create();
            let content = tx.create();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(300.0))
                .height(Length::points(200.0));
            tx.edit::<Layout>(sc)
                .width(Length::points(300.0))
                .height(Length::points(200.0))
                .flex_direction(FlexDirection::Row);
            let mut scroll_edit = tx.edit::<Scroll>(sc).axes(ScrollAxes::Horizontal);
            if self.with_snap_listener {
                scroll_edit = scroll_edit.listeners(EventSet::one(ScrollEvent::Snap));
            }
            let _ = scroll_edit;
            tx.edit::<Haptic>(sc).packed(pack_haptic_trigger(
                0,
                HapticTrigger::Snap,
                Some(PressHaptic::Selection),
            ));
            tx.edit::<Layout>(content)
                .width(Length::points(1200.0))
                .height(Length::points(200.0))
                .flex_shrink(0.0);
            tx.set_children(sc, &[content]);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut self.changes);
            *self.scroller.lock().expect("scroller lock") = sc;
            return AppFrame::Direct {
                changes: &self.changes,
            };
        }
        AppFrame::Clean
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        for ev in events.iter() {
            if ev.scroll_event() == Some(ScrollEvent::Snap) {
                self.snap_events
                    .lock()
                    .expect("snap_events lock")
                    .push((ev.node(), ev.x(), ev.y()));
            }
        }
        false
    }
}

struct MockDirectEnv {
    ops: nativeview_abi::OwnedHostOps<nativeview_haptics::NvModHapticsHostOps>,
}

impl MockDirectEnv {
    fn new(backend: Arc<dyn HapticsBackend>) -> Box<Self> {
        Box::new(Self {
            ops: box_haptics_host_ops(backend),
        })
    }

    unsafe extern "C" fn get_ops(
        ctx: *mut core::ffi::c_void,
        service_id: nativeview_abi::InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const core::ffi::c_void {
        if ctx.is_null()
            || service_id.0 != NV_MOD_HAPTICS_SERVICE_ID.0
            || schema_hash != NV_MOD_HAPTICS_SCHEMA_HASH
            || expected_size != core::mem::size_of::<nativeview_haptics::NvModHapticsHostOps>()
        {
            return core::ptr::null();
        }
        // SAFETY: `ctx` is a pinned `Box<MockDirectEnv>` alive for the test's scope.
        let this = unsafe { &*(ctx as *const Self) };
        this.ops.as_ptr().cast()
    }

    fn env(&self) -> NvDirectHostEnv {
        NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
            surface: SurfaceToken::new(SurfaceId::ROOT, 1),
            env_ctx: (self as *const Self).cast_mut().cast(),
            get_host_ops: Some(Self::get_ops),
            alloc_async_slot: None,
            cancel_async_slot: None,
            async_done: None,
            wake: None,
        }
    }
}

#[test]
fn dispatch_haptic_event_scroll_snap_is_zero_alloc_and_respects_disabled_and_trigger_isolation() {
    assert_counts_only_this_thread();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (snap_node, disabled_child, press_only) = {
        let mut tx = store.tx();
        let snap_node = tx.create();
        let disabled_parent = tx.create();
        let disabled_child = tx.create();
        let press_only = tx.create();

        tx.edit::<Haptic>(snap_node).packed(pack_haptic_trigger(
            0,
            HapticTrigger::Snap,
            Some(PressHaptic::Impact(ImpactStyle::Light)),
        ));
        tx.edit::<Interaction>(disabled_parent).disabled(true);
        tx.edit::<Haptic>(disabled_child).packed(pack_haptic_trigger(
            0,
            HapticTrigger::Snap,
            Some(PressHaptic::Selection),
        ));
        tx.set_children(disabled_parent, &[disabled_child]);

        tx.edit::<Haptic>(press_only).packed(pack_haptic_trigger(
            0,
            HapticTrigger::PressActivate,
            Some(PressHaptic::Selection),
        ));
        tx.set_children(NodeId::ROOT, &[snap_node, disabled_parent, press_only]);
        tx.commit_into(&mut changes);
        (snap_node, disabled_child, press_only)
    };

    let mem = MemoryHaptics::new();
    let mut batch = EventBatchBuf::with_capacity(4, 0);
    batch.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: snap_node, timestamp: TimestampUs(1), x: 150.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    batch.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: snap_node, timestamp: TimestampUs(2), x: 300.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    batch.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: disabled_child, timestamp: TimestampUs(3), x: 300.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    batch.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: press_only, timestamp: TimestampUs(4), x: 300.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    let view = batch.as_validated();

    // ScrollEvent::Scroll never fires Snap haptic.
    assert!(!dispatch_haptic_event(&store, &view.get(0).expect("ev 0"), &mem));
    // ScrollEvent::Snap fires HapticTrigger::Snap on enabled node.
    assert!(dispatch_haptic_event(&store, &view.get(1).expect("ev 1"), &mem));
    // Disabled subtree stays silent.
    assert!(!dispatch_haptic_event(&store, &view.get(2).expect("ev 2"), &mem));
    // Node with only PressActivate stays silent on ScrollEvent::Snap.
    assert!(!dispatch_haptic_event(&store, &view.get(3).expect("ev 3"), &mem));
    assert_eq!(mem.log(), vec![RecordedHaptic::Impact(ImpactStyle::Light)]);

    // Strict CountingAlloc == 0 guard on steady-state Snap dispatch.
    let no_alloc = CountingNoAllocHaptics::default();
    let snap_ev = view.get(1).expect("snap ev");
    assert!(dispatch_haptic_event(&store, &snap_ev, &no_alloc));
    let (_, allocs) = count_allocs(|| {
        for _ in 0..200 {
            assert!(dispatch_haptic_event(&store, &snap_ev, &no_alloc));
        }
    });
    assert_eq!(allocs, 0, "ScrollEvent::Snap haptic dispatch must allocate 0 bytes");
    assert_eq!(no_alloc.plays.load(Ordering::Relaxed), 201);
}

#[test]
fn runtime_paging_carousel_fling_fires_scroll_snap_and_haptic_with_and_without_app_listener() {
    for with_snap_listener in [true, false] {
        let mem = Arc::new(MemoryHaptics::new());
        let scroller_slot = Arc::new(Mutex::new(NodeId::NULL));
        let snap_events = Arc::new(Mutex::new(Vec::new()));
        let app = CarouselApp {
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            built: false,
            with_snap_listener,
            scroller: Arc::clone(&scroller_slot),
            snap_events: Arc::clone(&snap_events),
        };

        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport {
                width: 300.0,
                height: 200.0,
                scale_factor: 1.0,
            })
            .build();
        rt.attach_app(Box::new(app)).expect("attach app");
        let behavior = ComposedScrollBehavior::new()
            .with_fling(ExponentialDecayFling(DecaySpec::apple()))
            .with_snap(PageSnap)
            .with_spring(SpringReturn::apple());
        rt.set_scroll_physics(Box::new(PooledScrollPhysics::new(behavior)))
            .expect("set scroll physics");
        let _ = rt.tick_ex(0.016, 16).expect("initial tick");
        let _hook = install_haptics_runtime(&mut rt, Arc::clone(&mem)).expect("install haptics");
        let sc = *scroller_slot.lock().expect("scroller lock");
        assert!(!sc.is_null());

        // Gentle swipe left by 180px (past slop + half a 300px page) -> snaps cleanly to page 1 (x = 300).
        let mut drag = EventBatchBuf::with_capacity(4, 0);
        drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(100_000), event: InteractionEvent::PointerDown, x: 250.0, y: 100.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
        drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(200_000), event: InteractionEvent::PointerMove, x: 150.0, y: 100.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
        drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(350_000), event: InteractionEvent::PointerMove, x: 70.0, y: 100.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
        drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(500_000), event: InteractionEvent::PointerUp, x: 70.0, y: 100.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
        rt.dispatch_events(drag.as_validated()).expect("dispatch drag");

        let mut now_ms = 160u64;
        for _ in 0..400 {
            let outcome = rt.tick_ex(1.0 / 120.0, now_ms).expect("tick");
            now_ms += 8;
            if outcome.demand.is_idle() && !mem.log().is_empty() {
                break;
            }
        }

        assert_eq!(
            mem.log(),
            vec![RecordedHaptic::Selection],
            "HapticTrigger::Snap must fire exactly once on page-1 settle (with_snap_listener={with_snap_listener})"
        );
        let snaps = snap_events.lock().expect("snap_events lock");
        if with_snap_listener {
            assert_eq!(snaps.len(), 1);
            assert_eq!(snaps[0].0, sc);
            assert!(
                (snaps[0].1 - 300.0).abs() < 0.5,
                "expected page-1 snap x=300, got {}",
                snaps[0].1
            );
        } else {
            assert!(
                snaps.is_empty(),
                "interceptor-only ScrollEvent::Snap must NOT leak to Stage 3 app when Scroll::LISTENERS lacks Snap"
            );
        }
    }
}

#[test]
fn view_macro_haptic_snap_subscribes_passively_without_mutating_non_scroll_nodes() {
    assert_counts_only_this_thread();
    let mem = Arc::new(MemoryHaptics::new());
    let env = MockDirectEnv::new(Arc::clone(&mem) as Arc<dyn HapticsBackend>);
    let snapped_x = Rc::new(Cell::new(-1.0f32));
    let snapped_x_cb = Rc::clone(&snapped_x);
    let disabled_snapped = Rc::new(Cell::new(false));
    let disabled_snapped_cb = Rc::clone(&disabled_snapped);

    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cb = Rc::clone(&snapped_x_cb);
        let dcb = Rc::clone(&disabled_snapped_cb);
        Node::new().children((
            Node::new()
                .on_scroll_snap(move |cx| {
                    cb.set(cx.event().x());
                })
                .haptic_snap(PressHaptic::Selection),
            Node::new()
                .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
                .haptic_snap(PressHaptic::Impact(ImpactStyle::Medium)),
            Node::new()
                .haptic_snap(PressHaptic::Impact(ImpactStyle::Light))
                .with(ScrollProps::new().axes(ScrollAxes::Horizontal)),
            Node::new().haptic_snap(PressHaptic::Selection),
            Node::new()
                .with(table_effect(true, |tx, n, d| {
                    tx.edit::<Interaction>(n).disabled(*d);
                }))
                .children(
                    Node::new()
                        .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
                        .on_scroll_snap(move |_| {
                            dcb.set(true);
                        })
                        .haptic_snap(PressHaptic::Selection),
                ),
        ))
    });
    let mut app = ReactiveRuntimeApp::new(surface);
    app.bind_direct_host(Some(env.env()));
    let _ = app.render_frame(FrameId(1));

    let wrapper = app.surface().store().children(NodeId::ROOT)[0];
    let kids = app.surface().store().children(wrapper);
    let with_cb = kids[0];
    let scroll_then_haptic = kids[1];
    let haptic_then_scroll = kids[2];
    let plain_non_scroll = kids[3];
    let disabled_scroller = app.surface().store().children(kids[4])[0];

    // Non-scroll node with `.haptic_snap(...)` MUST NOT materialize a `Scroll` row (would turn it
    // into a `ScrollAxes::Vertical` scroll container!).
    assert!(
        !app.surface().store().has::<Scroll>(plain_non_scroll),
        "haptic_snap on a non-scroll node must NOT attach a Scroll table row"
    );

    // Scroll containers (regardless of modifier order) must keep `Horizontal` and passively
    // subscribe to `ScrollEvent::Snap`.
    for nid in [scroll_then_haptic, haptic_then_scroll] {
        let sc = app
            .surface()
            .store()
            .try_row::<Scroll>(nid)
            .expect("scroll node must have Scroll row");
        assert_eq!(sc.axes(), ScrollAxes::Horizontal);
        assert!(sc.listeners().contains(ScrollEvent::Snap));
    }

    // Dispatching snap to a passive haptic-only scroller MUST return `false` (no redundant app
    // re-render!) while still firing `ViewHapticInterceptor`.
    let mut passive_batch = EventBatchBuf::with_capacity(2, 0);
    passive_batch.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: scroll_then_haptic, timestamp: TimestampUs(1), x: 300.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    passive_batch.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: haptic_then_scroll, timestamp: TimestampUs(2), x: 600.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    let any_handled = app.dispatch_events(passive_batch.as_validated());
    assert!(
        !any_handled,
        "passive haptic_snap without on_scroll_snap must return any_handled == false (no redundant re-render)"
    );

    // Dispatching snap to explicit callback node returns `true` and invokes handler; disabled
    // subtree suppresses BOTH `on_scroll_snap` callback AND haptic.
    let mut cb_batch = EventBatchBuf::with_capacity(2, 0);
    cb_batch.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: with_cb, timestamp: TimestampUs(3), x: 300.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    cb_batch.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: disabled_scroller, timestamp: TimestampUs(4), x: 300.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    assert!(app.dispatch_events(cb_batch.as_validated()));
    assert_eq!(snapped_x.get(), 300.0);
    assert!(
        !disabled_snapped.get(),
        "disabled subtree must suppress on_scroll_snap callback"
    );
    assert_eq!(
        mem.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Medium),
            RecordedHaptic::Impact(ImpactStyle::Light),
            RecordedHaptic::Selection,
        ]
    );
    app.bind_direct_host(None);

    // Zero-alloc guard on ViewHapticInterceptor handling ScrollEvent::Snap.
    let no_alloc = Arc::new(CountingNoAllocHaptics::default());
    let env2 = MockDirectEnv::new(Arc::clone(&no_alloc) as Arc<dyn HapticsBackend>);
    let surface2 = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new()
            .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
            .haptic_snap(PressHaptic::Selection)
    });
    let mut app2 = ReactiveRuntimeApp::new(surface2);
    app2.bind_direct_host(Some(env2.env()));
    let _ = app2.render_frame(FrameId(1));
    let n2 = app2.surface().store().children(NodeId::ROOT)[0];
    let mut b2 = EventBatchBuf::with_capacity(1, 0);
    b2.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: n2, timestamp: TimestampUs(10), x: 300.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    assert!(!app2.dispatch_events(b2.as_validated()));

    let (_, allocs) = count_allocs(|| {
        for _ in 0..100 {
            assert!(!app2.dispatch_events(b2.as_validated()));
        }
    });
    assert_eq!(allocs, 0, "ViewHapticInterceptor ScrollEvent::Snap must allocate 0 bytes");
    assert_eq!(no_alloc.plays.load(Ordering::Relaxed), 101);
    app2.bind_direct_host(None);
}

#[test]
fn runtime_and_view_haptic_interceptors_never_double_fire() {
    let mem = Arc::new(MemoryHaptics::new());
    let env = MockDirectEnv::new(Arc::clone(&mem) as Arc<dyn HapticsBackend>);
    let surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            Node() {
                Node(
                    on_press: |_| {},
                    haptic: PressHaptic::Impact(ImpactStyle::Heavy),
                ) {}
                Node(
                    with: ScrollProps::new().axes(ScrollAxes::Horizontal),
                    on_scroll_snap: |_| {},
                    haptic_snap: PressHaptic::Selection,
                ) {}
            }
        }
    });
    let mut app = ReactiveRuntimeApp::new(surface);
    app.bind_direct_host(Some(env.env()));
    let _ = app.render_frame(FrameId(1));
    let wrapper = app.surface().store().children(NodeId::ROOT)[0];
    let kids = app.surface().store().children(wrapper);
    let btn = kids[0];
    let scroller = kids[1];

    let mut rt = RuntimeBuilder::new().build();
    rt.attach_app(Box::new(app)).expect("attach app");
    let _ = rt.tick_ex(0.016, 16).expect("initial tick");
    let _hook = install_haptics_runtime(&mut rt, Arc::clone(&mem)).expect("install runtime haptics");

    let mut batch = EventBatchBuf::with_capacity(2, 0);
    batch.push_press(SurfaceId::ROOT, btn, TimestampUs(100), 10.0, 10.0);
    batch.push_scroll_snap(nativeview_abi::ScrollEventInput { surface: SurfaceId::ROOT, node: scroller, timestamp: TimestampUs(200), x: 300.0, y: 0.0, content_width: 1200.0, content_height: 200.0 });
    rt.dispatch_events(batch.as_validated()).expect("dispatch");

    assert_eq!(
        mem.log(),
        vec![
            RecordedHaptic::Impact(ImpactStyle::Heavy),
            RecordedHaptic::Selection,
        ],
        "each event must fire haptics exactly once when both runtime and view interceptors are active"
    );

    // Repeated dispatch with identical timestamps must still fire once per dispatch (never 2x, never 0x).
    for _ in 0..3 {
        rt.dispatch_events(batch.as_validated()).expect("repeat dispatch");
    }
    assert_eq!(mem.log().len(), 8);
}

#[test]
fn set_reduced_motion_immediately_dispatches_snap_alongside_second_animating_container() {
    struct DualScrollApp {
        store: NodeStore,
        changes: ChangeSet,
        built: bool,
        snap_sc: Arc<Mutex<NodeId>>,
        mom_sc: Arc<Mutex<NodeId>>,
        snaps: Arc<Mutex<Vec<(NodeId, f32)>>>,
    }

    impl RuntimeApp for DualScrollApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            if !self.built {
                self.built = true;
                let mut tx = self.store.tx();
                let snap_sc = tx.create();
                let snap_content = tx.create();
                let mom_sc = tx.create();
                let mom_content = tx.create();

                tx.edit::<Layout>(NodeId::ROOT)
                    .width(Length::points(300.0))
                    .height(Length::points(400.0))
                    .flex_direction(FlexDirection::Column);
                tx.edit::<Layout>(snap_sc)
                    .width(Length::points(300.0))
                    .height(Length::points(200.0))
                    .flex_direction(FlexDirection::Row);
                tx.edit::<Scroll>(snap_sc)
                    .axes(ScrollAxes::Horizontal)
                    .paging(true)
                    .listeners(EventSet::one(ScrollEvent::Snap));
                tx.edit::<Haptic>(snap_sc).packed(pack_haptic_trigger(
                    0,
                    HapticTrigger::Snap,
                    Some(PressHaptic::Selection),
                ));
                tx.edit::<Layout>(snap_content)
                    .width(Length::points(1200.0))
                    .height(Length::points(200.0))
                    .flex_shrink(0.0);
                tx.set_children(snap_sc, &[snap_content]);

                tx.edit::<Layout>(mom_sc)
                    .width(Length::points(300.0))
                    .height(Length::points(200.0))
                    .flex_direction(FlexDirection::Row);
                tx.edit::<Scroll>(mom_sc).axes(ScrollAxes::Horizontal);
                tx.edit::<Layout>(mom_content)
                    .width(Length::points(2400.0))
                    .height(Length::points(200.0))
                    .flex_shrink(0.0);
                tx.set_children(mom_sc, &[mom_content]);

                tx.set_children(NodeId::ROOT, &[snap_sc, mom_sc]);
                tx.commit_into(&mut self.changes);
                *self.snap_sc.lock().expect("snap_sc") = snap_sc;
                *self.mom_sc.lock().expect("mom_sc") = mom_sc;
                return AppFrame::Direct {
                    changes: &self.changes,
                };
            }
            AppFrame::Clean
        }

        fn direct_store(&self) -> Option<&NodeStore> {
            Some(&self.store)
        }

        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
            Some(&mut self.store)
        }

        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for ev in events.iter() {
                if ev.scroll_event() == Some(ScrollEvent::Snap) {
                    self.snaps.lock().expect("snaps").push((ev.node(), ev.x()));
                }
            }
            false
        }
    }

    let mem = Arc::new(MemoryHaptics::new());
    let snap_sc_slot = Arc::new(Mutex::new(NodeId::NULL));
    let mom_sc_slot = Arc::new(Mutex::new(NodeId::NULL));
    let snaps = Arc::new(Mutex::new(Vec::new()));
    let app = DualScrollApp {
        store: NodeStore::new(),
        changes: ChangeSet::default(),
        built: false,
        snap_sc: Arc::clone(&snap_sc_slot),
        mom_sc: Arc::clone(&mom_sc_slot),
        snaps: Arc::clone(&snaps),
    };

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 300.0,
            height: 400.0,
            scale_factor: 1.0,
        })
        .build();
    rt.attach_app(Box::new(app)).expect("attach");
    let behavior = ComposedScrollBehavior::new()
        .with_fling(ExponentialDecayFling(DecaySpec::apple()))
        .with_spring(SpringReturn::apple());
    rt.set_scroll_physics(Box::new(PooledScrollPhysics::new(behavior)))
        .expect("set physics");
    let _ = rt.tick_ex(0.016, 16).expect("initial tick");
    let _hook = install_haptics_runtime(&mut rt, Arc::clone(&mem)).expect("install haptics");
    let snap_sc = *snap_sc_slot.lock().expect("snap_sc");

    // 1. Start a mid-flight snap animation on `snap_sc` (top half: y=100).
    let mut drag_a = EventBatchBuf::with_capacity(4, 0);
    drag_a.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(100_000), event: InteractionEvent::PointerDown, x: 250.0, y: 100.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    drag_a.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(200_000), event: InteractionEvent::PointerMove, x: 70.0, y: 100.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    drag_a.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(350_000), event: InteractionEvent::PointerUp, x: 70.0, y: 100.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    rt.dispatch_events(drag_a.as_validated()).expect("drag A");

    // 2. Start a fast fling (momentum) on `mom_sc` (bottom half: y=300) so physics stays active.
    let mut drag_b = EventBatchBuf::with_capacity(4, 0);
    drag_b.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(400_000), event: InteractionEvent::PointerDown, x: 280.0, y: 300.0, pointer_id: 2, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    drag_b.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(416_000), event: InteractionEvent::PointerMove, x: 180.0, y: 300.0, pointer_id: 2, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    drag_b.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(432_000), event: InteractionEvent::PointerMove, x: 40.0, y: 300.0, pointer_id: 2, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    drag_b.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(440_000), event: InteractionEvent::PointerUp, x: 40.0, y: 300.0, pointer_id: 2, buttons: 0, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    rt.dispatch_events(drag_b.as_validated()).expect("drag B");

    // Step once (neither has settled yet).
    let _ = rt.tick_ex(1.0 / 120.0, 450).expect("mid tick");
    assert!(snaps.lock().expect("snaps").is_empty());
    assert!(mem.log().is_empty());

    // 3. Toggle reduced motion ON: `snap_sc` must settle AND dispatch immediately even while `mom_sc` keeps animating!
    rt.set_reduced_motion(true).expect("set_reduced_motion");
    assert_eq!(
        mem.log(),
        vec![RecordedHaptic::Selection],
        "set_reduced_motion(true) must immediately fire HapticTrigger::Snap"
    );
    {
        let s = snaps.lock().expect("snaps");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].0, snap_sc);
        assert!((s[0].1 - 300.0).abs() < 0.5);
    }

    // 4. Subsequent ticks advancing `mom_sc` must never drop or duplicate `snap_sc`'s snap.
    for i in 0..30 {
        let _ = rt.tick_ex(1.0 / 120.0, 460 + i * 8).expect("post tick");
    }
    assert_eq!(snaps.lock().expect("snaps").len(), 1);
    assert_eq!(mem.log().len(), 1);
}
