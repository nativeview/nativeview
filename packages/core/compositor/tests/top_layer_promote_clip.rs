//! Paint-time `OVERRIDE_TOP_LAYER_PROMOTE` and `OVERRIDE_CLIP_RECT` in [`CompositorScene`]:
//! a promoted child of an `overflow: hidden` card replays after every sibling with no ancestor
//! clip on the stack and at its unchanged layout box; clearing the promotion restores the clipped
//! in-flow paint; a clip override replays as a rounded inset `clip-path` (replacing an authored
//! one) and updates through the incremental paint path; steady replay allocates nothing.

use std::cell::Cell;

use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    CompositorFrameHooks, CompositorScene, LocalPaintOp, NoPlugins, ReplaySink, SceneSyncEnv,
    SyncCommitParams, replay_scene_into,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, StackingOverrides, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, Layout, Overflow, Visual, register_core_tables};
use nativeview_tables::transform::Transform2D;
use nativeview_tables::{ClipShape, ClipShapeRes};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

const CARD: Rgba = Rgba::rgb(15, 23, 42);
const FLYER: Rgba = Rgba::rgb(220, 38, 38);
const SIBLING: Rgba = Rgba::rgb(22, 163, 74);

#[derive(Default)]
struct Hooks {
    promoted: Cell<Option<NodeId>>,
    clip: Cell<Option<(NodeId, LayoutRect, f32)>>,
}

impl StackingOverrides for Hooks {
    fn resolve_transform(&self, _: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        base
    }
}

impl CompositorFrameHooks for Hooks {
    fn is_empty(&self) -> bool {
        false
    }
    fn has_top_layer_promotions(&self) -> bool {
        self.promoted.get().is_some()
    }
    fn is_top_layer_promoted(&self, node: NodeId) -> bool {
        self.promoted.get() == Some(node)
    }
    fn resolve_clip_rect(&self, node: NodeId) -> Option<(LayoutRect, f32)> {
        self.clip.get().filter(|c| c.0 == node).map(|c| (c.1, c.2))
    }
}

/// One painted background: its color, world rect, and the scopes active while it painted.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fill {
    color: ColorRgba,
    rect: LayoutRect,
    overflow_clips: usize,
    clip_path: Option<(LayoutRect, ClipShapeKey)>,
}

/// `ClipShape::Inset` fields (the only shape this test pushes).
type ClipShapeKey = [f32; 5];

#[derive(Default)]
struct RecordingSink {
    clips: Vec<LayoutRect>,
    clip_paths: Vec<(LayoutRect, ClipShapeKey)>,
    fills: Vec<Fill>,
}

impl ReplaySink for RecordingSink {
    fn push_opacity(&mut self, _: f32) {}
    fn pop_opacity(&mut self) {}
    fn push_transform(&mut self, _: [f32; 6]) {}
    fn pop_transform(&mut self) {}
    fn push_clip(&mut self, rect: LayoutRect, _: f32) {
        self.clips.push(rect);
    }
    fn pop_clip(&mut self) {
        self.clips.pop().expect("balanced clip");
    }
    fn push_clip_path(&mut self, rect: LayoutRect, shape: &ClipShape) {
        let key = match *shape {
            ClipShape::Inset { top, right, bottom, left, radius } => [top, right, bottom, left, radius],
            // Any other shape never matches an expected inset.
            _ => [f32::NAN; 5],
        };
        self.clip_paths.push((rect, key));
    }
    fn pop_clip_path(&mut self) {
        self.clip_paths.pop().expect("balanced clip path");
    }
    fn paint_local_op(&mut self, _: &CompositorScene, op: LocalPaintOp, wx: f32, wy: f32, w: f32, h: f32) {
        if let LocalPaintOp::FillRoundedRect { color, .. } = op {
            self.fills.push(Fill {
                color,
                rect: LayoutRect { x: wx, y: wy, width: w, height: h },
                overflow_clips: self.clips.len(),
                clip_path: self.clip_paths.last().copied(),
            });
        }
    }
    fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {}
    fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
}

struct Fixture {
    store: NodeStore,
    layout: LaidOutScene<TaffyStoreLayout>,
    comp: CompositorScene,
    hooks: Hooks,
    flyer: NodeId,
}

const VIEWPORT: Viewport = Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 };

impl Fixture {
    /// Root → `card` (120×60 at 20,20, `overflow: hidden`) → [`flyer` 200×40, `sibling` 80×20].
    fn new(flyer_clip_path: bool) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let flyer = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).padding_left(Length::points(20.0)).padding_top(Length::points(20.0));
            let (card, flyer, sibling) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(card)
                .width(Length::points(120.0))
                .height(Length::points(60.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Visual>(card).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden).background(CARD);
            for (id, w, h, color) in [(flyer, 200.0, 40.0, FLYER), (sibling, 80.0, 20.0, SIBLING)] {
                tx.edit::<Layout>(id).width(Length::points(w)).height(Length::points(h)).flex_shrink(0.0);
                tx.edit::<Visual>(id).background(color);
            }
            if flyer_clip_path {
                tx.edit::<Visual>(flyer).clip_path(Some(&ClipShapeRes(ClipShape::circle(0.5, 0.5, 0.5))));
            }
            tx.set_children(card, &[flyer, sibling]);
            tx.set_children(NodeId::ROOT, &[card]);
            tx.commit_into(&mut changes);
            flyer
        };
        let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
        layout.set_viewport(VIEWPORT);
        layout.commit_frame(&store, &changes);
        let mut f = Self { store, layout, comp: CompositorScene::new(), hooks: Hooks::default(), flyer };
        f.full_sync();
        f
    }

    /// The full resync a hook requests when its promoted set changes.
    fn full_sync(&mut self) {
        let changes = ChangeSet::default();
        let Self { store, layout, comp, hooks, .. } = self;
        comp.sync_commit(
            &env(store, layout, hooks),
            SyncCommitParams {
                changes: &changes,
                viewport: VIEWPORT,
                viewport_dirty: true,
                layout_ran: false,
                plugin_dirty_nodes: &[],
                plugin_base_epoch_changed: false,
            },
            None,
        );
    }

    fn replay(&self) -> Vec<Fill> {
        let mut sink = RecordingSink::default();
        replay_scene_into(&self.comp, &mut sink);
        assert!(sink.clips.is_empty() && sink.clip_paths.is_empty(), "balanced replay");
        sink.fills
    }

    fn flyer_rect(&self) -> LayoutRect {
        self.layout.layout_of(self.flyer).expect("flyer laid out")
    }
}

fn env<'a>(
    store: &'a NodeStore,
    layout: &'a LaidOutScene<TaffyStoreLayout>,
    hooks: &'a Hooks,
) -> SceneSyncEnv<'a, TaffyStoreLayout, Hooks, NoPlugins> {
    SceneSyncEnv {
        store,
        layout_scene: layout,
        focused_node: None,
        frame_hooks: hooks,
        plugins: &NoPlugins,
        plugin_epochs: &[],
        base_plugin_epoch: 0,
    }
}

fn colors(fills: &[Fill]) -> Vec<ColorRgba> {
    fills.iter().map(|f| f.color).collect()
}

fn find(fills: &[Fill], color: Rgba) -> Fill {
    *fills.iter().find(|f| f.color == ColorRgba::from(color)).expect("painted")
}

#[test]
fn promoted_child_escapes_parent_clip_and_paints_last_then_restores() {
    let mut f = Fixture::new(false);
    let layout_before = f.flyer_rect();
    let in_flow = f.replay();
    assert_eq!(colors(&in_flow), vec![CARD.into(), FLYER.into(), SIBLING.into()]);
    assert_eq!(find(&in_flow, FLYER).overflow_clips, 1, "in flow, the card clips the flyer");

    f.hooks.promoted.set(Some(f.flyer));
    f.full_sync();
    let promoted = f.replay();
    assert_eq!(
        colors(&promoted),
        vec![CARD.into(), SIBLING.into(), FLYER.into()],
        "the promoted flyer paints above its later sibling"
    );
    let fly = find(&promoted, FLYER);
    assert_eq!(fly.overflow_clips, 0, "no ancestor clip is active for the promoted flyer");
    assert_eq!(fly.rect, layout_before, "it paints at its own unclipped layout box");
    assert_eq!(f.flyer_rect(), layout_before, "promotion never runs layout");
    assert_eq!(find(&promoted, SIBLING), find(&in_flow, SIBLING), "siblings are untouched");

    f.hooks.promoted.set(None);
    f.full_sync();
    assert_eq!(f.replay(), in_flow, "clearing the promotion restores the clipped in-flow paint");
}

#[test]
fn clip_override_replays_as_rounded_inset_and_updates_incrementally() {
    let mut f = Fixture::new(true);
    let r = f.flyer_rect();
    let clip = LayoutRect { x: 10.0, y: 5.0, width: 50.0, height: 20.0 };
    f.hooks.clip.set(Some((f.flyer, clip, 8.0)));
    f.full_sync();
    let fly = find(&f.replay(), FLYER);
    // inset(top, right, bottom, left, radius) of the (10, 5, 50, 20) sub-rect of a 200×40 box.
    assert_eq!(fly.clip_path, Some((r, [5.0, 140.0, 15.0, 10.0, 8.0])), "override replaces the authored circle");
    assert_eq!(fly.overflow_clips, 1);

    // A clip-only change re-emits through the dirty paint path (no full sync).
    f.hooks.clip.set(Some((f.flyer, LayoutRect { x: 0.0, y: 0.0, width: 100.0, height: 40.0 }, 0.0)));
    let syncs = f.comp.stats().layout_tree_syncs;
    let flyer = f.flyer;
    let Fixture { store, layout, comp, hooks, .. } = &mut f;
    comp.update_dirty_paint_nodes(&env(store, layout, hooks), &[flyer], None);
    assert_eq!(f.comp.stats().layout_tree_syncs, syncs);
    assert_eq!(find(&f.replay(), FLYER).clip_path, Some((r, [0.0, 100.0, 0.0, 0.0, 0.0])));

    // Promotion and clip compose: the clip follows the escaped flyer, the card clip does not.
    f.hooks.promoted.set(Some(f.flyer));
    f.full_sync();
    let fly = find(&f.replay(), FLYER);
    assert_eq!((fly.overflow_clips, fly.clip_path), (0, Some((r, [0.0, 100.0, 0.0, 0.0, 0.0]))));

    // Settling the clip restores the authored circle.
    f.hooks.clip.set(None);
    f.hooks.promoted.set(None);
    f.full_sync();
    let mut sink = RecordingSink::default();
    let circle_seen = Cell::new(false);
    struct CircleSink<'a>(&'a mut RecordingSink, &'a Cell<bool>);
    impl ReplaySink for CircleSink<'_> {
        fn push_opacity(&mut self, _: f32) {}
        fn pop_opacity(&mut self) {}
        fn push_transform(&mut self, _: [f32; 6]) {}
        fn pop_transform(&mut self) {}
        fn push_clip(&mut self, r: LayoutRect, rad: f32) { self.0.push_clip(r, rad); }
        fn pop_clip(&mut self) { self.0.pop_clip(); }
        fn push_clip_path(&mut self, _: LayoutRect, shape: &ClipShape) {
            self.1.set(matches!(shape, ClipShape::Circle { .. }));
        }
        fn pop_clip_path(&mut self) {}
        fn paint_local_op(&mut self, _: &CompositorScene, _: LocalPaintOp, _: f32, _: f32, _: f32, _: f32) {}
        fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {}
        fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
    }
    replay_scene_into(&f.comp, &mut CircleSink(&mut sink, &circle_seen));
    assert!(circle_seen.get(), "the authored clip-path returns after the override settles");
}

#[test]
fn steady_promoted_replay_and_rect_updates_are_zero_alloc() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u64>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc positive probe must record heap allocs");

    let mut f = Fixture::new(false);
    f.hooks.promoted.set(Some(f.flyer));
    f.hooks.clip.set(Some((f.flyer, LayoutRect { x: 4.0, y: 4.0, width: 60.0, height: 30.0 }, 6.0)));
    f.full_sync();
    struct NullSink;
    impl ReplaySink for NullSink {
        fn push_opacity(&mut self, _: f32) {}
        fn pop_opacity(&mut self) {}
        fn push_transform(&mut self, _: [f32; 6]) {}
        fn pop_transform(&mut self) {}
        fn push_clip(&mut self, _: LayoutRect, _: f32) {}
        fn pop_clip(&mut self) {}
        fn push_clip_path(&mut self, _: LayoutRect, _: &ClipShape) {}
        fn pop_clip_path(&mut self) {}
        fn paint_local_op(&mut self, _: &CompositorScene, _: LocalPaintOp, _: f32, _: f32, _: f32, _: f32) {}
        fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {}
        fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
    }
    let flyer = [f.flyer];
    let Fixture { store, layout, comp, hooks, .. } = &mut f;
    let env = env(store, layout, hooks);
    for _ in 0..4 {
        comp.update_rect_override_nodes(&env, &flyer);
        replay_scene_into(comp, &mut NullSink);
    }
    let (_, allocs) = count_allocs(|| {
        for _ in 0..60 {
            comp.update_rect_override_nodes(&env, &flyer);
            replay_scene_into(comp, &mut NullSink);
        }
    });
    assert_eq!(allocs, 0, "steady promoted + clipped replay must not allocate");
}
