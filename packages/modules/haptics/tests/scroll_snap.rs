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
use nativeview_view::{view, Node, ReactiveSurface};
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
    batch.push_scroll(SurfaceId::ROOT, snap_node, TimestampUs(1), 150.0, 0.0, 1200.0, 200.0);
    batch.push_scroll_snap(SurfaceId::ROOT, snap_node, TimestampUs(2), 300.0, 0.0, 1200.0, 200.0);
    batch.push_scroll_snap(SurfaceId::ROOT, disabled_child, TimestampUs(3), 300.0, 0.0, 1200.0, 200.0);
    batch.push_scroll_snap(SurfaceId::ROOT, press_only, TimestampUs(4), 300.0, 0.0, 1200.0, 200.0);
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
        drag.push_pointer_raw(
            SurfaceId::ROOT,
            TimestampUs(100_000),
            InteractionEvent::PointerDown,
            250.0,
            100.0,
            1,
            1,
            NV_POINTER_TYPE_TOUCH,
            EventFlags::EMPTY,
        );
        drag.push_pointer_raw(
            SurfaceId::ROOT,
            TimestampUs(200_000),
            InteractionEvent::PointerMove,
            150.0,
            100.0,
            1,
            1,
            NV_POINTER_TYPE_TOUCH,
            EventFlags::EMPTY,
        );
        drag.push_pointer_raw(
            SurfaceId::ROOT,
            TimestampUs(350_000),
            InteractionEvent::PointerMove,
            70.0,
            100.0,
            1,
            1,
            NV_POINTER_TYPE_TOUCH,
            EventFlags::EMPTY,
        );
        drag.push_pointer_raw(
            SurfaceId::ROOT,
            TimestampUs(500_000),
            InteractionEvent::PointerUp,
            70.0,
            100.0,
            1,
            0,
            NV_POINTER_TYPE_TOUCH,
            EventFlags::EMPTY,
        );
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
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].0, sc);
        assert!(
            (snaps[0].1 - 300.0).abs() < 0.5,
            "expected page-1 snap x=300, got {}",
            snaps[0].1
        );
    }
}

#[test]
fn view_macro_haptic_snap_subscribes_and_fires_zero_alloc_on_reactive_surface() {
    assert_counts_only_this_thread();
    let mem = Arc::new(MemoryHaptics::new());
    let env = MockDirectEnv::new(Arc::clone(&mem) as Arc<dyn HapticsBackend>);
    let snapped_x = Rc::new(Cell::new(-1.0f32));
    let snapped_x_cb = Rc::clone(&snapped_x);

    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cb = Rc::clone(&snapped_x_cb);
        view! {
            Node() {
                Node(
                    on_scroll_snap: move |cx| { cb.set(cx.event().x()); },
                    haptic_snap: PressHaptic::Selection,
                ) {}
                Node(haptic_snap: PressHaptic::Impact(ImpactStyle::Medium)) {}
            }
        }
    });
    let mut app = ReactiveRuntimeApp::new(surface);
    app.bind_direct_host(Some(env.env()));
    let _ = app.render_frame(FrameId(1));

    let wrapper = app.surface().store().children(NodeId::ROOT)[0];
    let kids = app.surface().store().children(wrapper);
    let with_cb = kids[0];
    let haptic_only = kids[1];

    // Both nodes must have ScrollEvent::Snap in Scroll::LISTENERS so lazy hosts emit it!
    for nid in [with_cb, haptic_only] {
        assert!(
            app.surface()
                .store()
                .try_row::<Scroll>(nid)
                .is_some_and(|s| s.listeners().contains(ScrollEvent::Snap)),
            "haptic_snap must register ScrollEvent::Snap listener on Scroll table"
        );
    }

    let mut batch = EventBatchBuf::with_capacity(2, 0);
    batch.push_scroll_snap(SurfaceId::ROOT, with_cb, TimestampUs(1), 300.0, 0.0, 1200.0, 200.0);
    batch.push_scroll_snap(SurfaceId::ROOT, haptic_only, TimestampUs(2), 600.0, 0.0, 1200.0, 200.0);
    app.dispatch_events(batch.as_validated());

    assert_eq!(snapped_x.get(), 300.0);
    assert_eq!(
        mem.log(),
        vec![
            RecordedHaptic::Selection,
            RecordedHaptic::Impact(ImpactStyle::Medium),
        ]
    );
    app.bind_direct_host(None);

    // Zero-alloc guard on ViewHapticInterceptor handling ScrollEvent::Snap.
    let no_alloc = Arc::new(CountingNoAllocHaptics::default());
    let env2 = MockDirectEnv::new(Arc::clone(&no_alloc) as Arc<dyn HapticsBackend>);
    let surface2 = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new().haptic_snap(PressHaptic::Selection)
    });
    let mut app2 = ReactiveRuntimeApp::new(surface2);
    app2.bind_direct_host(Some(env2.env()));
    let _ = app2.render_frame(FrameId(1));
    let n2 = app2.surface().store().children(NodeId::ROOT)[0];
    let mut b2 = EventBatchBuf::with_capacity(1, 0);
    b2.push_scroll_snap(SurfaceId::ROOT, n2, TimestampUs(10), 300.0, 0.0, 1200.0, 200.0);
    app2.dispatch_events(b2.as_validated());

    let (_, allocs) = count_allocs(|| {
        for _ in 0..100 {
            app2.dispatch_events(b2.as_validated());
        }
    });
    assert_eq!(allocs, 0, "ViewHapticInterceptor ScrollEvent::Snap must allocate 0 bytes");
    assert_eq!(no_alloc.plays.load(Ordering::Relaxed), 101);
    app2.bind_direct_host(None);
}
