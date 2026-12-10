//! `OVERRIDE_TOP_LAYER_PROMOTE` publication: a promoted node inside an `overflow: hidden` parent
//! is published as a hoisted top-layer root (`top_layer_states` + a trailing `overlays` entry at
//! its visual box) with its layout rect, its siblings' rects, and `NodeStore` untouched; settling
//! restores the scene's own column; steady-state promoted and idle publishes allocate nothing.

use std::hint::black_box;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    NodeId, NvLayoutRect, NvOverlayFlags, NvOverlayItem, NvOverlayLayer, SceneFact,
    NV_TOP_LAYER_STATE_HIDDEN, NV_TOP_LAYER_STATE_HOISTED, NV_TOP_LAYER_STATE_NONE,
};
use nativeview_engine::ext::frame::{
    FrameTickHook, NodePublishOverride, ScenePublishOverrides, TickDemand, OVERRIDE_RECT,
    OVERRIDE_TOP_LAYER_PROMOTE,
};
use nativeview_engine::{SlotWaker, Viewport};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Transaction};
use nativeview_tables::tables::{
    FlexDirection, Layout, Overflow, Overlay, OverlayFlags, Scroll, Visual,
};
use nativeview_test_support::count_allocs;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

#[derive(Default)]
struct Promotions {
    active: Vec<NodePublishOverride>,
    dirty: bool,
}

struct PromoteHook(Arc<Mutex<Promotions>>);

impl FrameTickHook for PromoteHook {
    fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        TickDemand::Idle
    }
    fn take_publish_dirty(&mut self) -> bool {
        std::mem::take(&mut self.0.lock().expect("lock").dirty)
    }
    fn has_publish_overrides(&self) -> bool {
        !self.0.lock().expect("lock").active.is_empty()
    }
    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        out.entries.extend_from_slice(&self.0.lock().expect("lock").active);
    }
}

struct Fixture {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
    hook: Arc<Mutex<Promotions>>,
    waker: SlotWaker,
}

impl Fixture {
    fn new(build: impl FnOnce(&mut Transaction<'_>)) -> Self {
        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
            .build();
        let hook = Arc::new(Mutex::new(Promotions::default()));
        let (_, waker) = rt.add_tick_hook(Box::new(PromoteHook(Arc::clone(&hook)))).expect("hook");
        let mut f = Self {
            rt,
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
            hook,
            waker,
        };
        f.commit(build);
        f
    }

    fn commit(&mut self, build: impl FnOnce(&mut Transaction<'_>)) {
        let mut tx = self.store.tx();
        build(&mut tx);
        tx.commit_into(&mut self.changes);
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.rt.submit_nv02(&self.buf).expect("submit");
    }

    /// Replaces the hook's active overrides and publishes one frame.
    fn set(&mut self, active: &[NodePublishOverride]) {
        {
            let mut h = self.hook.lock().expect("lock");
            h.active.clear();
            h.active.extend_from_slice(active);
            h.dirty = true;
        }
        self.waker.wake();
        assert!(self.rt.tick(0.016).expect("tick"), "override change publishes a frame");
    }

    fn frame(&self) -> Frame {
        let g = self.rt.acquire_scene().expect("acquire");
        let v = g.view();
        let slice = |ptr: *const u32, n: u32| -> Vec<u32> {
            // SAFETY: `ptr` holds `n` indices for the read guard's lifetime.
            if n == 0 { Vec::new() } else { unsafe { std::slice::from_raw_parts(ptr, n as usize) }.to_vec() }
        };
        Frame {
            // SAFETY: `rects` holds `node_capacity` entries for the read guard's lifetime.
            rects: unsafe { std::slice::from_raw_parts(v.rects, v.node_capacity as usize) }.to_vec(),
            overlays: if v.overlay_count == 0 {
                Vec::new()
            } else {
                // SAFETY: `overlays` holds `overlay_count` entries for the read guard's lifetime.
                unsafe { std::slice::from_raw_parts(v.overlays, v.overlay_count as usize) }.to_vec()
            },
            states: g.facts().expect("facts").bytes(SceneFact::TopLayerStates).to_vec(),
            dirty: slice(v.dirty_indices, v.dirty_count),
            moved: slice(v.moved_indices, v.moved_count),
        }
    }
}

struct Frame {
    rects: Vec<NvLayoutRect>,
    overlays: Vec<NvOverlayItem>,
    states: Vec<u8>,
    dirty: Vec<u32>,
    moved: Vec<u32>,
}

fn promote(node: NodeId) -> NodePublishOverride {
    NodePublishOverride { mask: OVERRIDE_TOP_LAYER_PROMOTE, ..NodePublishOverride::new(node) }
}

fn sized(tx: &mut Transaction<'_>, id: NodeId, w: f32, h: f32) {
    tx.edit::<Layout>(id).width(Length::points(w)).height(Length::points(h)).flex_shrink(0.0);
}

/// Root → `card` (120×60, `overflow: hidden`) → [`flyer` 200×40, `sibling` 80×20].
fn clipped_card(tx: &mut Transaction<'_>) -> (NodeId, NodeId, NodeId) {
    let (card, flyer, sibling) = (tx.create(), tx.create(), tx.create());
    sized(tx, card, 120.0, 60.0);
    tx.edit::<Layout>(card).flex_direction(FlexDirection::Column);
    tx.edit::<Visual>(card).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
    sized(tx, flyer, 200.0, 40.0);
    sized(tx, sibling, 80.0, 20.0);
    tx.set_children(card, &[flyer, sibling]);
    tx.set_children(NodeId::ROOT, &[card]);
    (card, flyer, sibling)
}

#[test]
fn promoted_node_hoists_at_its_layout_box_and_settles_back_without_layout_change() {
    let mut ids = (NodeId::NULL, NodeId::NULL, NodeId::NULL);
    let mut f = Fixture::new(|tx| ids = clipped_card(tx));
    let (card, flyer, sibling) = ids;
    let before = f.frame();
    assert!(before.overlays.is_empty());
    assert_eq!(before.states[flyer.index()], NV_TOP_LAYER_STATE_NONE);

    f.set(&[promote(flyer)]);
    let on = f.frame();
    assert_eq!(on.states[flyer.index()], NV_TOP_LAYER_STATE_HOISTED);
    assert_eq!(on.states[card.index()], NV_TOP_LAYER_STATE_NONE);
    assert_eq!(on.states[sibling.index()], NV_TOP_LAYER_STATE_NONE);
    let r = before.rects[flyer.index()];
    assert_eq!(
        on.overlays,
        vec![NvOverlayItem {
            node_id: flyer,
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
            flags: NvOverlayFlags::NONE,
            layer: NvOverlayLayer::POPOVER,
            _pad: 0,
            backdrop_color: 0,
            anchor_node_id: NodeId::NULL,
        }],
        "the promoted node's top-layer box is its full, unclipped layout box"
    );
    assert_eq!(on.rects, before.rects, "promotion runs no layout and moves no rect");
    assert!(on.dirty.contains(&(flyer.index() as u32)), "promoted node relinks: {:?}", on.dirty);
    assert!(on.dirty.contains(&(card.index() as u32)), "its parent relinks: {:?}", on.dirty);
    assert!(!on.dirty.contains(&(sibling.index() as u32)));

    // Steady promotion: no churn.
    f.set(&[promote(flyer)]);
    let steady = f.frame();
    assert_eq!(steady.overlays, on.overlays);
    assert!(steady.dirty.is_empty() && steady.moved.is_empty(), "{:?} {:?}", steady.dirty, steady.moved);

    // Settle: the hook stops reporting; the shadow notices on its own.
    f.set(&[]);
    let off = f.frame();
    assert_eq!(off.states, before.states, "settle restores the scene's own column");
    assert!(off.overlays.is_empty());
    assert_eq!(off.rects, before.rects);
    assert!(off.dirty.contains(&(flyer.index() as u32)) && off.dirty.contains(&(card.index() as u32)));
}

#[test]
fn promoted_box_follows_rect_override_and_ancestor_scroll() {
    let mut ids = (NodeId::NULL, NodeId::NULL);
    let mut f = Fixture::new(|tx| {
        let (list, item, filler) = (tx.create(), tx.create(), tx.create());
        sized(tx, list, 200.0, 100.0);
        tx.edit::<Layout>(list).flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(list).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
        tx.edit::<Scroll>(list);
        sized(tx, filler, 200.0, 60.0);
        sized(tx, item, 100.0, 50.0);
        let tail = tx.create();
        sized(tx, tail, 200.0, 400.0);
        tx.set_children(list, &[filler, item, tail]);
        tx.set_children(NodeId::ROOT, &[list]);
        ids = (list, item);
    });
    let (list, item) = ids;
    let base = f.frame().rects[item.index()];
    assert_eq!((base.y, base.height), (60.0, 50.0));

    f.rt.scroll_by(list, 0.0, 30.0).expect("scroll");
    f.set(&[promote(item)]);
    let ov = f.frame().overlays[0];
    assert_eq!((ov.x, ov.y, ov.width, ov.height), (base.x, 30.0, 100.0, 50.0), "scroll-shifted visual box");

    let moved = NodePublishOverride {
        mask: OVERRIDE_TOP_LAYER_PROMOTE | OVERRIDE_RECT,
        rect: NvLayoutRect { x: 40.0, y: 90.0, width: 150.0, height: 70.0 },
        ..NodePublishOverride::new(item)
    };
    f.set(&[moved]);
    let fr = f.frame();
    assert_eq!(
        (fr.overlays[0].x, fr.overlays[0].y, fr.overlays[0].width, fr.overlays[0].height),
        (40.0, 60.0, 150.0, 70.0),
        "the rect override is a layout-space rect carried by the ancestor scroll"
    );
    assert!(fr.moved.contains(&(item.index() as u32)) || fr.dirty.contains(&(item.index() as u32)));
}

#[test]
fn promotion_skips_hidden_overlay_and_display_none_subtrees_and_existing_overlays() {
    let mut ids = [NodeId::NULL; 4];
    let mut f = Fixture::new(|tx| {
        let (closed, in_closed, gone, in_gone) = (tx.create(), tx.create(), tx.create(), tx.create());
        sized(tx, closed, 50.0, 50.0);
        tx.edit::<Overlay>(closed).options(OverlayFlags::empty());
        sized(tx, in_closed, 10.0, 10.0);
        tx.set_children(closed, &[in_closed]);
        sized(tx, gone, 50.0, 50.0);
        tx.edit::<Layout>(gone).display(nativeview_tables::tables::Display::None);
        sized(tx, in_gone, 10.0, 10.0);
        tx.set_children(gone, &[in_gone]);
        tx.set_children(NodeId::ROOT, &[closed, gone]);
        ids = [closed, in_closed, gone, in_gone];
    });
    let [closed, in_closed, _gone, in_gone] = ids;
    let before = f.frame();
    assert_eq!(before.states[closed.index()], NV_TOP_LAYER_STATE_HIDDEN);

    f.set(&[promote(in_closed), promote(in_gone), promote(closed), promote(NodeId::ROOT)]);
    let fr = f.frame();
    assert!(fr.overlays.is_empty(), "nothing hidden or already in the top layer promotes: {:?}", fr.overlays);
    assert_eq!(fr.states, before.states);
}

#[test]
fn several_promotions_publish_in_hook_order_after_open_overlays() {
    let mut ids = [NodeId::NULL; 3];
    let mut f = Fixture::new(|tx| {
        let (dlg, a, b) = (tx.create(), tx.create(), tx.create());
        sized(tx, dlg, 100.0, 100.0);
        tx.edit::<Overlay>(dlg).options(OverlayFlags::OPEN);
        sized(tx, a, 20.0, 20.0);
        sized(tx, b, 30.0, 30.0);
        tx.set_children(NodeId::ROOT, &[dlg, a, b]);
        ids = [dlg, a, b];
    });
    let [dlg, a, b] = ids;
    f.set(&[promote(b), promote(a), promote(b)]);
    let order: Vec<NodeId> = f.frame().overlays.iter().map(|o| o.node_id).collect();
    assert_eq!(order, vec![dlg, b, a], "open overlays first, then promotions in hook order, deduplicated");
}

#[test]
fn promoted_and_idle_publishes_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Vec::<u64>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc positive probe must record heap allocs");

    let mut ids = (NodeId::NULL, NodeId::NULL, NodeId::NULL);
    let mut f = Fixture::new(|tx| ids = clipped_card(tx));
    let flyer = ids.1;
    let at = |x: f32| NodePublishOverride {
        mask: OVERRIDE_TOP_LAYER_PROMOTE | OVERRIDE_RECT,
        rect: NvLayoutRect { x, y: 10.0, width: 200.0, height: 40.0 },
        ..NodePublishOverride::new(flyer)
    };
    // Warm every grow-only buffer (promote, move while promoted, settle, idle).
    for i in 0..4 {
        f.set(&[at(i as f32)]);
        f.set(&[at(i as f32 + 0.5)]);
        f.set(&[]);
        f.set(&[]);
    }
    f.hook.lock().expect("lock").active.reserve(4);

    let mut run = |active: bool| {
        count_allocs(|| {
            for i in 0..30 {
                {
                    let mut h = f.hook.lock().expect("lock");
                    h.active.clear();
                    if active {
                        h.active.push(at(i as f32));
                    }
                    h.dirty = true;
                }
                f.waker.wake();
                assert!(f.rt.tick(0.016).expect("tick"));
                let g = f.rt.acquire_scene().expect("acquire");
                assert_eq!(g.view().overlay_count, u32::from(active));
                black_box(g.facts().expect("facts").bytes(SceneFact::TopLayerStates)[flyer.index()]);
            }
        })
        .1
    };
    assert_eq!(run(true), 0, "steady-state promoted publish must not allocate");
    assert_eq!(run(false), 0, "idle publish must not allocate");
}
