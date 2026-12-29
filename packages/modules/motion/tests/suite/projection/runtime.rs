//! Layout projection through `SurfaceRuntime` + [`DeclarativeMotionTickHook`] with real Taffy
//! layout: frame-0 FLIP poses published before the first tick (in-process and C-ABI hook
//! paths), top-layer promotion of a shared element leaving a clipped, scrolled list, scroll
//! carrying a live flight, handle scrubbing, and `CountingAlloc == 0` at 120 Hz.

use nativeview_abi::{
    FlexDirection, Key64, NodeId, NvSceneView, SceneFact, NV_TOP_LAYER_STATE_HOISTED,
};
use nativeview_motion::{
    write_layout_projection, DeclarativeMotionTickHook, LayoutAnimMode, LayoutProjection,
    SharedElementConfig,
};
use nativeview_motion::projection::ProjectionCommand;
use nativeview_physics::HeroRect;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Transaction};
use nativeview_tables::tables::{Layout, Overflow, Scroll, Transform, Visual};
use nativeview_test_support::count_allocs;
use nv_runtime::{SurfaceRuntime, TickDemand, TickPriority};

use super::super::common::{make_runtime, read_prop, scene_rect, submit_delta, CAbiRuntime};

const DT: f32 = 1.0 / 120.0;

/// Painted viewport box of `node`: its published rect under its published (center-origin)
/// translate + scale, shifted by `scroll` (sum of ancestor scroll offsets).
fn painted(v: &NvSceneView, node: NodeId, scroll: (f32, f32)) -> HeroRect {
    let r = scene_rect(v, node).expect("rect");
    let tx = read_prop(v, node, Transform::TRANSLATE_X).unwrap_or(0.0);
    let ty = read_prop(v, node, Transform::TRANSLATE_Y).unwrap_or(0.0);
    let sx = read_prop(v, node, Transform::SCALE_X).unwrap_or(1.0);
    let sy = read_prop(v, node, Transform::SCALE_Y).unwrap_or(1.0);
    let (cx, cy) = (r.x + r.width * 0.5 + tx - scroll.0, r.y + r.height * 0.5 + ty - scroll.1);
    let (w, h) = (r.width * sx, r.height * sy);
    HeroRect::new(cx - w * 0.5, cy - h * 0.5, w, h, 0.0)
}

#[track_caller]
fn near(a: HeroRect, b: HeroRect, eps: f32) {
    let ok = [(a.x, b.x), (a.y, b.y), (a.width, b.width), (a.height, b.height)].iter().all(|(p, q)| (p - q).abs() <= eps);
    assert!(ok, "expected {b:?}, got {a:?}");
}

fn hoisted(rt: &SurfaceRuntime, node: NodeId) -> bool {
    let g = rt.acquire_scene().expect("acquire");
    let states = g.facts().expect("facts").bytes(SceneFact::TopLayerStates).to_vec();
    states.get(node.index()) == Some(&NV_TOP_LAYER_STATE_HOISTED)
}

struct Fixture {
    rt: SurfaceRuntime,
    handle: nativeview_motion::DeclarativeMotionHandle,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        Self::with_hook(DeclarativeMotionTickHook::new())
    }

    fn with_hook(hook: DeclarativeMotionTickHook) -> Self {
        let mut rt = make_runtime();
        let handle = hook.handle();
        let _ = rt.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook)).expect("hook");
        Self { rt, handle, store: NodeStore::new(), changes: ChangeSet::default(), enc: WireEncoder::default(), buf: Vec::new() }
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut tx = self.store.tx();
        let out = f(&mut tx);
        tx.commit_into(&mut self.changes);
        submit_delta(&self.store, &self.changes, &mut self.enc, &mut self.buf, &mut self.rt);
        out
    }

    fn view<R>(&self, f: impl FnOnce(&NvSceneView) -> R) -> R {
        let g = self.rt.acquire_scene().expect("acquire");
        f(g.view())
    }

    fn settle(&mut self) {
        let settled = (0..2000u64).any(|i| self.rt.tick_ex(DT, 1000 + i * 8).expect("tick").demand == TickDemand::Idle);
        assert!(settled, "never settled");
    }
}

fn boxed(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let n = tx.create();
    tx.edit::<Layout>(n).width(Length::points(w)).height(Length::points(h)).flex_shrink(0.0);
    tx.edit::<Visual>(n).background(nativeview_store::Rgba::rgb(40, 90, 200));
    n
}

#[test]
fn list_removal_publishes_frame_zero_flip_then_glides_and_settles() {
    let mut f = Fixture::new();
    let (col, rows) = f.commit(|tx| {
        let col = boxed(tx, 200.0, 300.0);
        tx.edit::<Layout>(col).flex_direction(FlexDirection::Column);
        let rows: Vec<NodeId> = (0..3).map(|_| boxed(tx, 200.0, 40.0)).collect();
        for &r in &rows {
            write_layout_projection(tx, r, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
        }
        tx.set_children(NodeId::ROOT, &[col]);
        tx.set_children(col, &rows);
        (col, rows)
    });
    let before = f.view(|v| painted(v, rows[2], (0.0, 0.0)));
    f.commit(|tx| {
        tx.set_children(col, &rows[1..]);
        tx.remove(rows[0]);
    });
    f.view(|v| {
        assert!((scene_rect(v, rows[2]).unwrap().y - before.y + 40.0).abs() < 1e-3, "layout already moved up");
        near(painted(v, rows[2], (0.0, 0.0)), before, 1e-3);
    });
    assert_eq!(f.rt.tick_ex(DT, 8).expect("tick").demand, TickDemand::NextFrame);
    let mid = f.view(|v| painted(v, rows[2], (0.0, 0.0)));
    assert!(mid.y < before.y && mid.y > before.y - 40.0, "gliding: {mid:?}");
    f.settle();
    f.view(|v| {
        let r = scene_rect(v, rows[2]).unwrap();
        near(painted(v, rows[2], (0.0, 0.0)), HeroRect::new(r.x, r.y, r.width, r.height, 0.0), 1e-3);
        assert!(read_prop(v, rows[2], Transform::TRANSLATE_Y).is_none_or(|t| t == 0.0), "transform restored");
    });
}

/// A thumbnail inside a clipped, scrolled list; returns `(list, thumb)`.
fn clipped_list(f: &mut Fixture, key: &str) -> (NodeId, NodeId) {
    let cfg = SharedElementConfig::new();
    let (list, thumb) = f.commit(|tx| {
        let list = boxed(tx, 300.0, 120.0);
        tx.edit::<Layout>(list).flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(list).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
        tx.edit::<Scroll>(list);
        let spacer = boxed(tx, 300.0, 150.0);
        let thumb = boxed(tx, 80.0, 80.0);
        write_layout_projection(tx, thumb, Some(LayoutProjection {
            layout_id: Key64::of(key),
            shared: cfg,
            ..LayoutProjection::new(LayoutAnimMode::None)
        }));
        tx.set_children(NodeId::ROOT, &[list]);
        tx.set_children(list, &[spacer, thumb]);
        (list, thumb)
    });
    f.rt.scroll_by(list, 0.0, 100.0).expect("scroll");
    f.rt.tick_ex(DT, 4).expect("tick");
    (list, thumb)
}

fn open_detail(f: &mut Fixture, list: NodeId, thumb: NodeId, key: &str) -> NodeId {
    f.commit(|tx| {
        let spacer = tx.store().children(list)[0];
        tx.set_children(list, &[spacer]);
        tx.remove(thumb);
        let hero = boxed(tx, 390.0, 260.0);
        write_layout_projection(tx, hero, Some(LayoutProjection {
            layout_id: Key64::of(key),
            ..LayoutProjection::new(LayoutAnimMode::None)
        }));
        tx.set_children(NodeId::ROOT, &[list, hero]);
        hero
    })
}

#[test]
fn shared_element_escapes_a_clipped_scrolled_list_through_the_top_layer() {
    let mut f = Fixture::new();
    let (list, thumb) = clipped_list(&mut f, "card");
    let thumb_box = f.view(|v| painted(v, thumb, (0.0, 100.0)));
    assert!((thumb_box.y - 50.0).abs() < 1e-3, "150 - 100 scroll = 50: {thumb_box:?}");
    let hero = open_detail(&mut f, list, thumb, "card");
    assert!(hoisted(&f.rt, hero), "promoted on frame 0");
    f.view(|v| near(painted(v, hero, (0.0, 0.0)), thumb_box, 1e-2));
    for i in 0..10u64 {
        f.rt.tick_ex(DT, 100 + i * 8).expect("tick");
    }
    assert!(hoisted(&f.rt, hero), "promoted while flying");
    f.settle();
    assert!(!hoisted(&f.rt, hero), "promotion cleared on settle");
    f.view(|v| {
        let r = scene_rect(v, hero).unwrap();
        near(painted(v, hero, (0.0, 0.0)), HeroRect::new(r.x, r.y, r.width, r.height, 0.0), 1e-3);
    });
}

#[test]
fn scrolling_a_container_carries_its_flying_child() {
    let mut f = Fixture::new();
    let (list, rows) = f.commit(|tx| {
        let list = boxed(tx, 300.0, 120.0);
        tx.edit::<Layout>(list).flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(list).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
        tx.edit::<Scroll>(list);
        let rows: Vec<NodeId> = (0..6).map(|_| boxed(tx, 300.0, 50.0)).collect();
        write_layout_projection(tx, rows[5], Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
        tx.set_children(NodeId::ROOT, &[list]);
        tx.set_children(list, &rows);
        (list, rows)
    });
    f.commit(|tx| {
        tx.set_children(list, &rows[1..]);
        tx.remove(rows[0]);
    });
    f.rt.tick_ex(DT, 8).expect("tick");
    let before = f.view(|v| painted(v, rows[5], (0.0, 0.0)));
    f.rt.scroll_by(list, 0.0, 30.0).expect("scroll");
    f.rt.tick_ex(0.0, 9).expect("scroll publish");
    let after = f.view(|v| painted(v, rows[5], (0.0, 30.0)));
    near(after, HeroRect { y: before.y - 30.0, ..before }, 1e-2);
}

#[test]
fn handle_scrub_and_release_drive_the_published_flight() {
    let mut f = Fixture::new();
    let (list, thumb) = clipped_list(&mut f, "card");
    let from = f.view(|v| painted(v, thumb, (0.0, 100.0)));
    let hero = open_detail(&mut f, list, thumb, "card");
    let to = f.view(|v| {
        let r = scene_rect(v, hero).unwrap();
        HeroRect::new(r.x, r.y, r.width, r.height, 0.0)
    });
    f.handle.scrub_shared(Key64::of("card"), 0.25, (0.0, 0.0));
    f.rt.tick_ex(DT, 20).expect("tick");
    f.view(|v| near(painted(v, hero, (0.0, 0.0)), from.lerp(to, 0.25), 1e-2));
    f.rt.tick_ex(DT, 30).expect("tick");
    f.view(|v| near(painted(v, hero, (0.0, 0.0)), from.lerp(to, 0.25), 1e-2));
    f.handle.release_shared(Key64::of("card"), 0.0, 0.0, true);
    f.settle();
    assert!(!hoisted(&f.rt, hero));
}

/// An edge swipe's activating event navigates and scrubs at once: the scrub is queued before
/// the commit that creates the flight and must wait for that commit's layout, not be dropped.
#[test]
fn a_scrub_sent_with_the_navigation_applies_to_the_flight_it_creates() {
    let mut f = Fixture::new();
    let (list, thumb) = clipped_list(&mut f, "card");
    let from = f.view(|v| painted(v, thumb, (0.0, 100.0)));
    f.handle.scrub_shared(Key64::of("card"), 0.25, (0.0, 12.0));
    let hero = open_detail(&mut f, list, thumb, "card");
    let to = f.view(|v| {
        let r = scene_rect(v, hero).unwrap();
        HeroRect::new(r.x, r.y, r.width, r.height, 0.0)
    });
    for i in 0..3u64 {
        f.rt.tick_ex(DT, 20 + i * 8).expect("tick");
        let want = from.lerp(to, 0.25);
        f.view(|v| near(painted(v, hero, (0.0, 0.0)), HeroRect { y: want.y + 12.0, ..want }, 1e-2));
    }
    f.handle.release_shared(Key64::of("card"), 0.0, 0.0, true);
    f.settle();
    assert!(!hoisted(&f.rt, hero));
}

/// A flight cancelled back to its source holds there; a `Drop` sent while nothing moves and no
/// layout is pending applies on the next tick and republishes the node at its own box.
#[test]
fn a_drop_of_a_held_flight_republishes_on_the_tick() {
    let mut f = Fixture::new();
    let (list, thumb) = clipped_list(&mut f, "card");
    let from = f.view(|v| painted(v, thumb, (0.0, 100.0)));
    let hero = open_detail(&mut f, list, thumb, "card");
    f.handle.scrub_shared(Key64::of("card"), 0.5, (0.0, 0.0));
    f.rt.tick_ex(DT, 20).expect("tick");
    f.handle.release_shared(Key64::of("card"), 0.0, 0.0, false);
    f.settle();
    f.view(|v| near(painted(v, hero, (0.0, 0.0)), from, 1e-2));
    assert!(hoisted(&f.rt, hero), "held at the source in the top layer");
    f.handle.send_projection(ProjectionCommand::Drop { layout_id: Key64::of("card") });
    let o = f.rt.tick_ex(DT, 90_000).expect("drop tick");
    assert!(o.changed, "the dropped flight republishes");
    assert!(!hoisted(&f.rt, hero));
    f.view(|v| {
        let r = scene_rect(v, hero).unwrap();
        near(painted(v, hero, (0.0, 0.0)), HeroRect::new(r.x, r.y, r.width, r.height, 0.0), 1e-3);
    });
}

#[test]
fn c_abi_hook_publishes_the_same_frame_zero_shared_pose() {
    let rt = CAbiRuntime::new();
    rt.install_motion();
    let mut store = NodeStore::new();
    let (mut changes, mut enc, mut buf) = (ChangeSet::default(), WireEncoder::default(), Vec::new());
    let key = Key64::of("avatar");
    let spec = Some(LayoutProjection { layout_id: key, ..LayoutProjection::new(LayoutAnimMode::None) });
    let (col, thumb) = {
        let mut tx = store.tx();
        let col = boxed(&mut tx, 400.0, 400.0);
        tx.edit::<Layout>(col).flex_direction(FlexDirection::Column);
        tx.edit::<Transform>(col).scale_x(0.5).scale_y(0.5);
        let pad = boxed(&mut tx, 400.0, 100.0);
        let thumb = boxed(&mut tx, 40.0, 40.0);
        write_layout_projection(&mut tx, thumb, spec);
        tx.set_children(NodeId::ROOT, &[col]);
        tx.set_children(col, &[pad, thumb]);
        tx.commit_into(&mut changes);
        (col, thumb)
    };
    rt.submit_delta(&store, &changes, &mut enc, &mut buf);
    rt.tick_ex(DT, 4);
    let hero = {
        let mut tx = store.tx();
        let pad = tx.store().children(col)[0];
        tx.set_children(col, &[pad]);
        tx.remove(thumb);
        let hero = boxed(&mut tx, 200.0, 200.0);
        write_layout_projection(&mut tx, hero, spec);
        tx.set_children(NodeId::ROOT, &[col, hero]);
        tx.commit_into(&mut changes);
        hero
    };
    rt.submit_delta(&store, &changes, &mut enc, &mut buf);
    // The thumbnail (layout box (0, 100, 40, 40)) painted under its column's 0.5 scale about the
    // column center (200, 200): center (20, 120) -> (110, 160), size 20x20.
    let want = HeroRect::new(100.0, 150.0, 20.0, 20.0, 0.0);
    rt.with_scene(|v| near(painted(v, hero, (0.0, 0.0)), want, 1e-2));
}

#[test]
fn active_flights_and_idle_frames_allocate_nothing() {
    for timing in [None, Some(nativeview_motion::AdaptiveDurationSpec::PROJECTION)] {
        let mut hook = DeclarativeMotionTickHook::new();
        hook.set_adaptive_duration(timing);
        check_allocations(Fixture::with_hook(hook));
    }
}

fn check_allocations(mut f: Fixture) {
    let (list, thumb) = clipped_list(&mut f, "card");
    let _hero = open_detail(&mut f, list, thumb, "card");
    for i in 0..3u64 {
        f.rt.tick_ex(DT, 100 + i * 8).expect("warm");
    }
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");
    let (demand, allocs) = count_allocs(|| {
        let mut d = TickDemand::Idle;
        for i in 0..12u64 {
            d = f.rt.tick_ex(DT, 200 + i * 8).expect("tick").demand;
        }
        d
    });
    assert_eq!(demand, TickDemand::NextFrame, "still flying");
    assert_eq!(allocs, 0, "120 Hz shared-element flight allocates nothing");
    f.settle();
    let (_, idle) = count_allocs(|| {
        for i in 0..12u64 {
            f.rt.tick_ex(DT, 9000 + i * 8).expect("idle");
        }
    });
    assert_eq!(idle, 0, "idle frames allocate nothing");
}

#[test]
fn reduced_motion_hooks_never_start_flights() {
    let hook = DeclarativeMotionTickHook::with_preference(nativeview_motion::MotionPreference::Reduce);
    let mut f = Fixture::with_hook(hook);
    let (col, rows) = f.commit(|tx| {
        let col = boxed(tx, 200.0, 300.0);
        tx.edit::<Layout>(col).flex_direction(FlexDirection::Column);
        let rows: Vec<NodeId> = (0..2).map(|_| boxed(tx, 200.0, 40.0)).collect();
        write_layout_projection(tx, rows[1], Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
        tx.set_children(NodeId::ROOT, &[col]);
        tx.set_children(col, &rows);
        (col, rows)
    });
    f.commit(|tx| {
        tx.set_children(col, &rows[1..]);
        tx.remove(rows[0]);
    });
    f.view(|v| assert!(read_prop(v, rows[1], Transform::TRANSLATE_Y).is_none_or(|t| t == 0.0), "snapped"));
}

#[test]
fn a_layout_id_attached_to_a_laid_out_node_matches_without_a_layout_pass() {
    let mut f = Fixture::new();
    let (list, thumb) = clipped_list(&mut f, "card");
    let thumb_box = f.view(|v| painted(v, thumb, (0.0, 100.0)));
    let hero = f.commit(|tx| {
        let hero = boxed(tx, 390.0, 260.0);
        tx.set_children(NodeId::ROOT, &[list, hero]);
        hero
    });
    f.commit(|tx| {
        let spacer = tx.store().children(list)[0];
        tx.set_children(list, &[spacer]);
        tx.remove(thumb);
    });
    // Only `nv.motion` changes: the runtime publishes without running layout.
    f.commit(|tx| {
        write_layout_projection(tx, hero, Some(LayoutProjection {
            layout_id: Key64::of("card"),
            ..LayoutProjection::new(LayoutAnimMode::None)
        }));
    });
    assert!(hoisted(&f.rt, hero));
    f.view(|v| near(painted(v, hero, (0.0, 0.0)), thumb_box, 1e-2));
    f.settle();
    assert!(!hoisted(&f.rt, hero));
}

#[test]
fn a_hidden_covered_owner_at_rest_does_not_republish_every_frame() {
    let mut f = Fixture::new();
    let (_list, _thumb) = clipped_list(&mut f, "card");
    // Mount a second owner: the thumbnail stays mounted, covered (opacity 0).
    let hero = f.commit(|tx| {
        let hero = boxed(tx, 390.0, 260.0);
        write_layout_projection(tx, hero, Some(LayoutProjection {
            layout_id: Key64::of("card"),
            ..LayoutProjection::new(LayoutAnimMode::None)
        }));
        let kids = [tx.store().children(NodeId::ROOT), &[hero]].concat();
        tx.set_children(NodeId::ROOT, &kids);
        hero
    });
    f.settle();
    let _ = hero;
    let o = f.rt.tick_ex(DT, 50_000).expect("idle tick");
    assert_eq!(o.demand, TickDemand::Idle);
    assert!(!o.changed, "nothing to republish while the covered owner rests");
}

#[test]
fn replaying_an_existing_box_matches_the_store_and_c_abi_bit_for_bit() {
    let mut f = Fixture::new();
    let rt = CAbiRuntime::with_viewport(400.0, 300.0);
    rt.install_motion();
    let spec = Some(LayoutProjection {
        layout_id: Key64::of("replay"),
        ..LayoutProjection::new(LayoutAnimMode::None)
    });
    let hero = f.commit(|tx| {
        let col = boxed(tx, 360.0, 360.0);
        tx.edit::<Layout>(col).flex_direction(FlexDirection::Column);
        tx.edit::<Transform>(col).scale_x(0.5).scale_y(0.5);
        let source = boxed(tx, 40.0, 40.0);
        let hero = boxed(tx, 160.0, 160.0);
        write_layout_projection(tx, source, spec);
        tx.set_children(NodeId::ROOT, &[col]);
        tx.set_children(col, &[source, hero]);
        hero
    });
    rt.submit_packet(&f.buf);
    f.commit(|tx| write_layout_projection(tx, hero, spec));
    rt.submit_packet(&f.buf);
    let sample = |v: &NvSceneView| {
        let r = painted(v, hero, (0.0, 0.0));
        [r.x, r.y, r.width, r.height].map(f32::to_bits)
    };
    assert!(hoisted(&f.rt, hero));
    assert_eq!(f.view(sample), rt.with_scene(sample));
    for n in 1..=12 {
        f.rt.tick_ex(DT, n * 8).unwrap();
        rt.tick_ex(DT, n * 8);
        assert_eq!(f.view(sample), rt.with_scene(sample));
    }
}
