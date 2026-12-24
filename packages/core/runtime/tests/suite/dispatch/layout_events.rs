//! Integration and zero-allocation regression tests for `SurfaceRuntime` per-node
//! `LayoutEvent::Layout` delivery and bounded same-frame 2-pass pre-publish relayout.

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    EventSet, FrameId, LayoutEvent, NvLayoutRect, NvScrollOffset, ValidatedEvents,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::media::{MediaEnv, MediaQuery};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Layout, Responsive, Scroll, ScrollAxes,
};
use nativeview_test_support::count_allocs;
use nv_runtime::{AppFrame, FrameTickHook, RuntimeApp, RuntimeBuilder, SurfaceRuntime, TickDemand};

type LayoutLog = Arc<Mutex<Vec<(NodeId, f32, f32, f32, f32)>>>;

/// The app's `on_layout(store, changes, node, x, y, width, height)` reaction; `true` re-renders.
type OnLayout = Box<dyn FnMut(&mut NodeStore, &mut ChangeSet, NodeId, f32, f32, f32, f32) -> bool>;

struct DirectLayoutApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
    renders: Arc<AtomicUsize>,
    seen: LayoutLog,
    on_layout: OnLayout,
}

impl DirectLayoutApp {
    fn new(
        store: NodeStore,
        initial_changes: ChangeSet,
        on_layout: impl FnMut(&mut NodeStore, &mut ChangeSet, NodeId, f32, f32, f32, f32) -> bool
            + 'static,
    ) -> (Self, Arc<AtomicUsize>, LayoutLog) {
        let renders = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let app = Self {
            store,
            changes: initial_changes,
            dirty: true,
            renders: Arc::clone(&renders),
            seen: Arc::clone(&seen),
            on_layout: Box::new(on_layout),
        };
        (app, renders, seen)
    }
}

impl RuntimeApp for DirectLayoutApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.dirty {
            return AppFrame::Clean;
        }
        self.dirty = false;
        self.renders.fetch_add(1, Ordering::Relaxed);
        AppFrame::Direct { changes: &self.changes }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut dirtied = false;
        for ev in events.iter() {
            if ev.layout_event() == Some(LayoutEvent::Layout) && !ev.is_viewport() {
                let (id, x, y, w, h) = (ev.node(), ev.x(), ev.y(), ev.width(), ev.height());
                self.seen.lock().expect("lock").push((id, x, y, w, h));
                if (self.on_layout)(&mut self.store, &mut self.changes, id, x, y, w, h) {
                    self.dirty = true;
                    dirtied = true;
                }
            }
        }
        dirtied
    }

    fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
}

fn vp(width: f32, height: f32) -> Viewport {
    Viewport { width, height, scale_factor: 1.0 }
}

fn published_rect(rt: &SurfaceRuntime, id: NodeId) -> NvLayoutRect {
    let g = rt.acquire_scene().expect("acquire_scene");
    let v = g.view();
    assert!(id.index() < v.node_capacity as usize);
    // SAFETY: `g` holds the scene reader lock and `id.index() < node_capacity`.
    unsafe { *v.rects.add(id.index()) }
}

fn published_scroll_offsets(rt: &SurfaceRuntime) -> Vec<NvScrollOffset> {
    let g = rt.acquire_scene().expect("acquire_scene");
    let v = g.view();
    if v.scroll_count == 0 || v.scroll_offsets.is_null() {
        return Vec::new();
    }
    // SAFETY: `g` holds the scene reader lock for `scroll_count` entries.
    unsafe { std::slice::from_raw_parts(v.scroll_offsets, v.scroll_count as usize) }.to_vec()
}

fn published_moved(rt: &SurfaceRuntime) -> Vec<u32> {
    let g = rt.acquire_scene().expect("acquire_scene");
    let v = g.view();
    if v.moved_count == 0 || v.moved_indices.is_null() {
        return Vec::new();
    }
    // SAFETY: `g` holds the scene reader lock for `moved_count` entries.
    unsafe { std::slice::from_raw_parts(v.moved_indices, v.moved_count as usize) }.to_vec()
}

#[test]
fn initial_mount_delivers_layout_event_to_subscribed_children_before_first_publish() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (child_a, child_u) = {
        let mut tx = store.tx();
        let (a, u) = (tx.create(), tx.create());
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(a)
            .width(Length::percent(50.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(u).width(Length::points(120.0)).height(Length::points(25.0));
        tx.set_children(NodeId::ROOT, &[a, u]);
        tx.commit_into(&mut changes);
        (a, u)
    };

    let (app, renders, seen) = DirectLayoutApp::new(store, changes, |_, _, _, _, _, _, _| false);
    let mut rt = RuntimeBuilder::new().viewport(vp(400.0, 300.0)).app(Box::new(app)).build();

    let out = rt.tick_ex(1.0 / 60.0, 100).expect("initial tick");
    assert!(out.changed);
    assert_eq!(out.demand, TickDemand::Idle);
    assert_eq!(renders.load(Ordering::Relaxed), 1);

    let recorded = seen.lock().expect("lock").clone();
    assert_eq!(recorded, vec![(child_a, 0.0, 0.0, 200.0, 40.0)]);
    assert!(!recorded.iter().any(|&(id, ..)| id == child_u));
    assert_eq!(rt.acquire_scene().expect("scene").view().frame_id, 1);

    // Headless runtime with attached app never runs layout or panics.
    let mut hstore = NodeStore::new();
    let mut hchanges = ChangeSet::default();
    {
        let mut tx = hstore.tx();
        let a = tx.create();
        tx.edit::<Layout>(a).width(Length::points(50.0)).listeners(EventSet::one(LayoutEvent::Layout));
        tx.set_children(NodeId::ROOT, &[a]);
        tx.commit_into(&mut hchanges);
    }
    let (happ, hrenders, hseen) = DirectLayoutApp::new(hstore, hchanges, |_, _, _, _, _, _, _| false);
    let mut hrt = RuntimeBuilder::new().headless(true).app(Box::new(happ)).build();
    let hout = hrt.tick_ex(1.0 / 60.0, 100).expect("headless tick");
    assert!(hout.changed && hout.demand == TickDemand::Idle);
    assert_eq!(hrenders.load(Ordering::Relaxed), 1);
    assert!(hseen.lock().expect("lock").is_empty());
}

#[test]
fn two_pass_same_frame_convergence_updates_size_and_scroll_before_first_publish() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, child_a, sibling) = {
        let mut tx = store.tx();
        let (sc, a, sib, filler) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(NodeId::ROOT).width(Length::percent(100.0)).height(Length::percent(100.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(a)
            .width(Length::percent(100.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0)
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(sib).width(Length::percent(100.0)).height(Length::points(50.0)).flex_shrink(0.0);
        tx.edit::<Layout>(filler).width(Length::percent(100.0)).height(Length::points(1200.0)).flex_shrink(0.0);
        tx.set_children(sc, &[a, sib, filler]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, a, sib)
    };

    struct OnLayoutSpy {
        target: NodeId,
        published_heights: Arc<Mutex<Vec<f32>>>,
    }
    impl FrameTickHook for OnLayoutSpy {
        fn demand(&self) -> TickDemand {
            TickDemand::Idle
        }
        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
            TickDemand::Idle
        }
        fn on_layout(&mut self, _s: &NodeStore, rects: &[NvLayoutRect], _k: &[u8], _f: u32) -> TickDemand {
            self.published_heights.lock().expect("lock").push(rects[self.target.index()].height);
            TickDemand::Idle
        }
    }

    let spy_heights = Arc::new(Mutex::new(Vec::new()));
    let mut adjusted = false;
    let (app, renders, seen) = DirectLayoutApp::new(store, changes, move |st, ch, id, _, _, _, h| {
        if id == child_a && !adjusted && (h - 40.0).abs() < 0.5 {
            adjusted = true;
            let mut tx = st.tx();
            tx.edit::<Layout>(child_a).height(Length::points(96.0));
            tx.edit::<Scroll>(scroller).requested_scroll_y(Some(150.0)).requested_scroll_seq(1);
            tx.commit_into(ch);
            true
        } else {
            false
        }
    });

    let mut rt = RuntimeBuilder::new()
        .viewport(vp(400.0, 300.0))
        .tick_hook(Box::new(OnLayoutSpy { target: child_a, published_heights: Arc::clone(&spy_heights) }))
        .app(Box::new(app))
        .build();

    let out = rt.tick_ex(1.0 / 60.0, 100).expect("converged tick");
    assert!(out.changed);
    assert_eq!(out.demand, TickDemand::Idle);
    assert_eq!(renders.load(Ordering::Relaxed), 2);
    assert_eq!(rt.acquire_scene().expect("scene").view().frame_id, 1);
    assert_eq!(published_rect(&rt, child_a).height, 96.0);
    assert_eq!(published_rect(&rt, sibling).y, 96.0);

    let scrolls = published_scroll_offsets(&rt);
    let sc_entry = scrolls.iter().find(|s| s.node_id == scroller.raw()).expect("scroller offset");
    assert!(
        (sc_entry.y - 150.0).abs() < 0.5,
        "programmatic scroll from Pass 1 must publish in the same frame: {sc_entry:?}"
    );
    assert_eq!(*spy_heights.lock().expect("lock"), vec![96.0]);
    assert_eq!(
        *seen.lock().expect("lock"),
        vec![(child_a, 0.0, 0.0, 400.0, 40.0), (child_a, 0.0, 0.0, 400.0, 96.0)]
    );
}

#[test]
fn pass_one_newly_mounted_node_receives_initial_layout_event_direct_and_wire() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let child_a = {
        let mut tx = store.tx();
        let a = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(a)
            .width(Length::percent(50.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.set_children(NodeId::ROOT, &[a]);
        tx.commit_into(&mut changes);
        a
    };

    let child_b_slot = Arc::new(Mutex::new(None));
    let child_b_write = Arc::clone(&child_b_slot);
    let (app, renders, seen) = DirectLayoutApp::new(store, changes, move |st, ch, id, _, _, _, _| {
        let mut slot = child_b_write.lock().expect("lock");
        if id == child_a && slot.is_none() {
            let mut tx = st.tx();
            let b = tx.create();
            tx.edit::<Layout>(b)
                .width(Length::points(123.0))
                .height(Length::points(45.0))
                .listeners(EventSet::one(LayoutEvent::Layout));
            tx.set_children(NodeId::ROOT, &[child_a, b]);
            tx.commit_into(ch);
            *slot = Some(b);
            true
        } else {
            false
        }
    });

    let mut rt = RuntimeBuilder::new().viewport(vp(400.0, 300.0)).app(Box::new(app)).build();
    let out = rt.tick_ex(1.0 / 60.0, 100).expect("direct tick");
    assert!(out.changed && out.demand == TickDemand::Idle);
    assert_eq!(renders.load(Ordering::Relaxed), 2);
    let child_b = child_b_slot.lock().expect("lock").expect("child_b mounted");
    let recorded = seen.lock().expect("lock").clone();
    assert!(recorded.contains(&(child_a, 0.0, 0.0, 200.0, 40.0)));
    assert!(recorded.contains(&(child_b, 0.0, 40.0, 123.0, 45.0)));
    assert_eq!((published_rect(&rt, child_b).width, published_rect(&rt, child_b).height), (123.0, 45.0));

    // Also exercise `AppFrame::Wire` (replica store path) across Pass 0 -> Pass 1.
    struct WireMountApp {
        store: NodeStore,
        changes: ChangeSet,
        enc: WireEncoder,
        wire: Vec<u8>,
        child_a: NodeId,
        child_b: Arc<Mutex<Option<NodeId>>>,
        seen: Arc<Mutex<Vec<(NodeId, f32, f32)>>>,
        dirty: bool,
    }
    impl RuntimeApp for WireMountApp {
        fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
            if !self.dirty { return AppFrame::Clean; }
            self.dirty = false;
            AppFrame::Wire(&self.wire)
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut dirtied = false;
            for ev in events.iter() {
                if ev.layout_event() == Some(LayoutEvent::Layout) && !ev.is_viewport() {
                    let id = ev.node();
                    self.seen.lock().expect("lock").push((id, ev.width(), ev.height()));
                    let mut slot = self.child_b.lock().expect("lock");
                    if id == self.child_a && slot.is_none() {
                        let mut tx = self.store.tx();
                        let b = tx.create();
                        tx.edit::<Layout>(b)
                            .width(Length::points(77.0))
                            .height(Length::points(33.0))
                            .listeners(EventSet::one(LayoutEvent::Layout));
                        tx.set_children(NodeId::ROOT, &[self.child_a, b]);
                        tx.commit_into(&mut self.changes);
                        self.wire.clear();
                        self.enc.encode(&self.store, &self.changes, &mut self.wire);
                        *slot = Some(b);
                        self.dirty = true;
                        dirtied = true;
                    }
                }
            }
            dirtied
        }
    }

    let mut wstore = NodeStore::new();
    let mut wchanges = ChangeSet::default();
    let wa = {
        let mut tx = wstore.tx();
        let a = tx.create();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::percent(100.0)).height(Length::percent(100.0));
        tx.edit::<Layout>(a)
            .width(Length::percent(50.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.set_children(NodeId::ROOT, &[a]);
        tx.commit_into(&mut wchanges);
        a
    };
    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&wstore, &wchanges, &mut wire);
    let wb_slot = Arc::new(Mutex::new(None));
    let wseen = Arc::new(Mutex::new(Vec::new()));
    let mut wrt = RuntimeBuilder::new()
        .viewport(vp(400.0, 300.0))
        .app(Box::new(WireMountApp {
            store: wstore,
            changes: wchanges,
            enc,
            wire,
            child_a: wa,
            child_b: Arc::clone(&wb_slot),
            seen: Arc::clone(&wseen),
            dirty: true,
        }))
        .build();
    let wout = wrt.tick_ex(1.0 / 60.0, 100).expect("wire tick");
    assert!(wout.changed && wout.demand == TickDemand::Idle);
    let wb = wb_slot.lock().expect("lock").expect("wire child_b");
    let wrec = wseen.lock().expect("lock").clone();
    assert!(wrec.contains(&(wa, 200.0, 40.0)) && wrec.contains(&(wb, 77.0, 33.0)));
    assert_eq!((published_rect(&wrt, wb).width, published_rect(&wrt, wb).height), (77.0, 33.0));
}

#[test]
fn viewport_resize_and_media_env_deliver_layout_events_and_preserve_pass0_moved_siblings() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (child_a, ind_sibling, resp_node) = {
        let mut tx = store.tx();
        let (a, ind, resp) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Layout>(a)
            .width(Length::percent(50.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        // Unsubscribed sibling whose width changes in Pass 0 and stays untouched in Pass 1:
        // verifies `Pass0DeltaCarry` preserves Pass 0's `changed_rects` across Pass 1!
        tx.edit::<Layout>(ind).width(Length::percent(25.0)).height(Length::points(30.0));
        tx.edit::<Layout>(resp)
            .width(Length::points(50.3))
            .height(Length::points(20.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        let mut dark_patch = RowPatch::new();
        dark_patch.set(Layout::HEIGHT, Length::points(75.0));
        tx.edit::<Responsive>(resp).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::dark()),
            dark_patch,
        )])));
        tx.set_children(NodeId::ROOT, &[a, ind, resp]);
        tx.commit_into(&mut changes);
        (a, ind, resp)
    };

    let (app, renders, seen) = DirectLayoutApp::new(store, changes, move |st, ch, id, _, _, w, h| {
        if id == child_a && w >= 400.0 && (h - 88.0).abs() > 0.5 {
            let mut tx = st.tx();
            tx.edit::<Layout>(child_a).height(Length::points(88.0));
            tx.commit_into(ch);
            true
        } else {
            false
        }
    });

    let mut rt = RuntimeBuilder::new().viewport(vp(400.0, 300.0)).app(Box::new(app)).build();
    assert!(rt.tick_ex(1.0 / 60.0, 100).expect("initial tick").changed);
    assert_eq!(published_rect(&rt, ind_sibling).width, 100.0);
    seen.lock().expect("lock").clear();

    // Empty-delta viewport resize (400x300 -> 800x600).
    assert!(rt.set_viewport(vp(800.0, 600.0)).expect("set_viewport"));
    let out = rt.tick_ex(1.0 / 60.0, 200).expect("resize tick");
    assert!(out.changed && out.demand == TickDemand::Idle);
    assert_eq!(renders.load(Ordering::Relaxed), 2);
    assert_eq!(rt.acquire_scene().expect("scene").view().frame_id, 2);

    let recorded = seen.lock().expect("lock").clone();
    assert!(!recorded.iter().any(|&(id, _, _, w, _)| id == child_a && (w - 200.0).abs() < 0.5));
    assert!(recorded.iter().any(|&(id, _, _, w, h)| {
        id == child_a && (w - 400.0).abs() < 0.5 && (h - 40.0).abs() < 0.5
    }));
    assert_eq!((published_rect(&rt, child_a).width, published_rect(&rt, child_a).height), (400.0, 88.0));
    assert_eq!(published_rect(&rt, ind_sibling).width, 200.0);
    assert!(published_moved(&rt).contains(&(ind_sibling.index() as u32)));

    // Empty-delta `@media` change (`set_media_env` -> dark_mode: true).
    seen.lock().expect("lock").clear();
    assert!(rt.set_media_env(MediaEnv { dark_mode: true, ..MediaEnv::default() }).expect("dark"));
    assert!(rt.tick_ex(1.0 / 60.0, 300).expect("media tick").changed);
    assert_eq!(published_rect(&rt, resp_node).height, 75.0);
    assert!(seen
        .lock()
        .expect("lock")
        .iter()
        .any(|&(id, _, _, _, h)| id == resp_node && (h - 75.0).abs() < 0.5));

    // Empty-delta scale-factor change (1.0 -> 2.0): fractional width 50.3 snaps 50.0 -> 50.5.
    seen.lock().expect("lock").clear();
    assert!(rt
        .set_viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 2.0 })
        .expect("scale_factor 2.0"));
    assert!(rt.tick_ex(1.0 / 60.0, 400).expect("scale tick").changed);
    assert!((published_rect(&rt, resp_node).width - 50.5).abs() < 0.05);
    assert!(seen
        .lock()
        .expect("lock")
        .iter()
        .any(|&(id, _, _, w, _)| id == resp_node && (w - 50.5).abs() < 0.05));
}

#[test]
fn oscillating_layout_observer_terminates_within_bounded_pass_cap() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let child_a = {
        let mut tx = store.tx();
        let a = tx.create();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.0)).height(Length::points(300.0));
        tx.edit::<Layout>(a)
            .width(Length::points(200.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.set_children(NodeId::ROOT, &[a]);
        tx.commit_into(&mut changes);
        a
    };

    let (app, renders, seen) = DirectLayoutApp::new(store, changes, move |st, ch, id, _, _, _, h| {
        if id == child_a {
            let next_h = if (h - 40.0).abs() < 0.5 { 60.0 } else { 40.0 };
            let mut tx = st.tx();
            tx.edit::<Layout>(child_a).height(Length::points(next_h));
            tx.commit_into(ch);
            true
        } else {
            false
        }
    });

    let mut rt = RuntimeBuilder::new().viewport(vp(400.0, 300.0)).app(Box::new(app)).build();

    let out1 = rt.tick_ex(1.0 / 60.0, 100).expect("oscillating tick 1");
    assert!(out1.changed && out1.demand == TickDemand::NextFrame);
    assert_eq!(renders.load(Ordering::Relaxed), 4);
    assert_eq!(seen.lock().expect("lock").len(), 4);
    assert_eq!(published_rect(&rt, child_a).height, 60.0);
    assert_eq!(rt.acquire_scene().expect("scene").view().frame_id, 1);

    let out2 = rt.tick_ex(1.0 / 60.0, 116).expect("oscillating tick 2");
    assert!(out2.changed && out2.demand == TickDemand::NextFrame);
    assert_eq!(renders.load(Ordering::Relaxed), 8);
    assert_eq!(seen.lock().expect("lock").len(), 8);
    assert_eq!(published_rect(&rt, child_a).height, 60.0);
    assert_eq!(rt.acquire_scene().expect("scene").view().frame_id, 2);
}

#[test]
fn steady_state_layout_event_dispatch_and_two_pass_relayout_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Vec::<u8>::with_capacity(64)));
    assert!(probe >= 1, "CountingAlloc must observe allocations on this thread");

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (child_a, child_b) = {
        let mut tx = store.tx();
        let (a, b) = (tx.create(), tx.create());
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(a)
            .width(Length::percent(50.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(b)
            .width(Length::percent(50.0))
            .height(Length::points(30.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };

    struct ZeroAllocTwoPassApp {
        store: NodeStore,
        changes: ChangeSet,
        dirty: bool,
        child_a: NodeId,
        events_seen: Arc<AtomicUsize>,
    }
    impl RuntimeApp for ZeroAllocTwoPassApp {
        fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
            if !self.dirty { return AppFrame::Clean; }
            self.dirty = false;
            AppFrame::Direct { changes: &self.changes }
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut dirtied = false;
            for ev in events.iter() {
                if ev.layout_event() == Some(LayoutEvent::Layout) && !ev.is_viewport() {
                    self.events_seen.fetch_add(1, Ordering::Relaxed);
                    if ev.node() == self.child_a {
                        let target_h = ev.width() * 0.25;
                        if (ev.height() - target_h).abs() > 0.5 {
                            let mut tx = self.store.tx();
                            tx.edit::<Layout>(self.child_a).height(Length::points(target_h));
                            tx.commit_into(&mut self.changes);
                            self.dirty = true;
                            dirtied = true;
                        }
                    }
                }
            }
            dirtied
        }
        fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    }

    let seen_count = Arc::new(AtomicUsize::new(0));
    let mut rt = RuntimeBuilder::new()
        .viewport(vp(400.0, 300.0))
        .app(Box::new(ZeroAllocTwoPassApp {
            store,
            changes,
            dirty: true,
            child_a,
            events_seen: Arc::clone(&seen_count),
        }))
        .build();

    // Warm up initial mount and both alternating 2-pass viewport sizes.
    assert!(rt.tick_ex(1.0 / 60.0, 100).expect("warm mount").changed);
    assert!(rt.set_viewport(vp(800.0, 600.0)).expect("warm vp large"));
    assert!(rt.tick_ex(1.0 / 60.0, 116).expect("warm large").changed);
    assert!(rt.set_viewport(vp(400.0, 300.0)).expect("warm vp small"));
    assert!(rt.tick_ex(1.0 / 60.0, 132).expect("warm small").changed);

    let before = seen_count.load(Ordering::Relaxed);
    let (_, allocs) = count_allocs(|| {
        for i in 0u64..16 {
            let next_vp = if i % 2 == 0 { vp(800.0, 600.0) } else { vp(400.0, 300.0) };
            let expected_w = next_vp.width * 0.5;
            let expected_h = expected_w * 0.25;
            assert!(rt.set_viewport(next_vp).expect("set_viewport"));
            let out = rt.tick_ex(1.0 / 60.0, 200 + i * 16).expect("steady tick");
            assert!(out.changed && out.demand == TickDemand::Idle);
            assert_eq!(published_rect(&rt, child_a).width, expected_w);
            assert_eq!(published_rect(&rt, child_a).height, expected_h);
            assert_eq!(published_rect(&rt, child_b).y, expected_h);
        }
    });
    assert!(seen_count.load(Ordering::Relaxed) - before >= 32);
    assert_eq!(
        allocs, 0,
        "steady-state layout-event dispatch + 2-pass relayout + publish_scene must perform 0 allocs"
    );
}
