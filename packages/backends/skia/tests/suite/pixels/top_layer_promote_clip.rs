//! CPU-raster pixel verification of paint-time `OVERRIDE_TOP_LAYER_PROMOTE` and
//! `OVERRIDE_CLIP_RECT` through a [`CompositorFrameHook`]: a promoted child of an `overflow: hidden`
//! card paints its full box past the card edge, settling clips it again, and a clip override
//! clips the child's pixels to a rounded sub-rect. Hit-testing matches the pixels: a promoted
//! child inside a scrolled list hits at its scrolled box and bubbles to its card, a clip override
//! clips hits and keeps its size across an incremental relayout, and non-finite or negative
//! clips stay safe.

use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, EventSet, InteractionEvent, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{CompositorFrameHook, PixelBuffer, SkiaBackend, TargetsOf};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    FlexDirection, Interaction, Layout, Overflow, Scroll, Visual, register_core_tables,
};

const RED: (u8, u8, u8) = (220, 38, 38);
const CARD: (u8, u8, u8) = (15, 23, 42);
const BLACK: (u8, u8, u8) = (0, 0, 0);

#[derive(Default)]
struct State {
    promoted: Option<NodeId>,
    clip: Option<(NodeId, LayoutRect, f32)>,
    /// One pending structural change; the next `advance` requests a full resync.
    pending: bool,
}

struct OverrideHook(Arc<Mutex<State>>);

impl CompositorFrameHook for OverrideHook {
    fn register_tables(&self) {}
    fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
    fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
    fn advance(&mut self, _: f32) -> bool {
        std::mem::take(&mut self.0.lock().expect("lock").pending)
    }
    fn needs_next_frame(&self) -> bool {
        false
    }
    fn set_reduce_animations(&mut self, _: bool) -> bool {
        false
    }
    fn has_top_layer_promotions(&self) -> bool {
        self.0.lock().expect("lock").promoted.is_some()
    }
    fn is_top_layer_promoted(&self, node: NodeId) -> bool {
        self.0.lock().expect("lock").promoted == Some(node)
    }
    fn resolve_clip_rect(&self, node: NodeId) -> Option<(LayoutRect, f32)> {
        self.0.lock().expect("lock").clip.filter(|c| c.0 == node).map(|c| (c.1, c.2))
    }
    fn reset(&mut self) {}
}

/// 300×120 black root, padded 20 → `card` (120×60, `overflow: hidden`) → `flyer` 200×40 red
/// (a `Press` target).
fn setup() -> (SkiaBackend<TaffyStoreLayout>, NodeStore, NodeId, Arc<Mutex<State>>) {
    let mut flyer = NodeId::NULL;
    let (backend, store, state) = mount(|tx| {
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(120.0))
            .padding_left(Length::points(20.0))
            .padding_top(Length::points(20.0));
        let card = tx.create();
        flyer = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(60.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(card)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .background(Rgba::rgb(CARD.0, CARD.1, CARD.2));
        tx.edit::<Layout>(flyer).width(Length::points(200.0)).height(Length::points(40.0)).flex_shrink(0.0);
        tx.edit::<Visual>(flyer).background(Rgba::rgb(RED.0, RED.1, RED.2));
        tx.edit::<Interaction>(flyer).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(card, &[flyer]);
        tx.set_children(NodeId::ROOT, &[card]);
    });
    (backend, store, flyer, state)
}

/// Commits `build` over a black 300×120 root and installs the override hook.
fn mount(
    build: impl FnOnce(&mut nativeview_store::Transaction<'_>),
) -> (SkiaBackend<TaffyStoreLayout>, NodeStore, Arc<Mutex<State>>) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
        build(&mut tx);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::with_layout_and_text_engine(
        TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 300.0, height: 120.0, scale_factor: 1.0 });
    let state = Arc::new(Mutex::new(State::default()));
    backend.register_frame_hook(OverrideHook(Arc::clone(&state)));
    backend.commit(&store, &changes).expect("commit");
    (backend, store, state)
}

fn render(backend: &mut SkiaBackend<TaffyStoreLayout>) -> PixelBuffer {
    let mut pb = PixelBuffer::new(300, 120);
    backend.rasterize(&mut pb, ColorRgba::BLACK);
    pb
}

fn px(pb: &PixelBuffer, x: u32, y: u32) -> (u8, u8, u8) {
    pb.get_rgb(x, y).expect("pixel in bounds")
}

fn apply(backend: &mut SkiaBackend<TaffyStoreLayout>, store: &NodeStore, state: &Mutex<State>, f: impl FnOnce(&mut State)) {
    {
        let mut s = state.lock().expect("lock");
        f(&mut s);
        s.pending = true;
    }
    backend.advance_animations(store, 0.016);
}

#[test]
fn promoted_child_paints_past_parent_clip_and_settles_back() {
    let (mut backend, store, flyer, state) = setup();
    // The flyer spans x 20..220, y 20..60; the card clips it at x = 140.
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 30, 30), RED);
    assert_eq!(px(&pb, 180, 30), BLACK, "in flow, the card clips the flyer");
    assert_eq!(px(&pb, 30, 70), CARD);

    apply(&mut backend, &store, &state, |s| s.promoted = Some(flyer));
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 180, 30), RED, "the promoted flyer escapes the card clip");
    assert_eq!(px(&pb, 215, 55), RED);
    assert_eq!(px(&pb, 225, 30), BLACK, "at its own layout box, not stretched");
    assert_eq!(px(&pb, 30, 70), CARD, "the card still paints below");

    apply(&mut backend, &store, &state, |s| s.promoted = None);
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 180, 30), BLACK, "settling restores the parent clip");
    assert_eq!(px(&pb, 30, 30), RED);
}

#[test]
fn clip_override_clips_pixels_to_rounded_sub_rect() {
    let (mut backend, store, flyer, state) = setup();
    // Visible window x 30..90, y 25..55 (box-local 10, 5, 60×30), radius 10.
    let clip = LayoutRect { x: 10.0, y: 5.0, width: 60.0, height: 30.0 };
    apply(&mut backend, &store, &state, |s| s.clip = Some((flyer, clip, 10.0)));
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 60, 40), RED, "inside the clip window");
    assert_eq!(px(&pb, 25, 40), CARD, "left of the window shows the card");
    assert_eq!(px(&pb, 100, 40), CARD, "right of the window shows the card");
    assert_eq!(px(&pb, 60, 22), CARD, "above the window");
    assert_eq!(px(&pb, 31, 26), CARD, "rounded corner cut");
    assert_eq!(px(&pb, 40, 35), RED);

    // Promoted and clipped: the window keeps following the flyer outside the card.
    let wide = LayoutRect { x: 100.0, y: 0.0, width: 100.0, height: 40.0 };
    apply(&mut backend, &store, &state, |s| {
        s.promoted = Some(flyer);
        s.clip = Some((flyer, wide, 0.0));
    });
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 180, 30), RED, "clip window past the card edge");
    assert_eq!(px(&pb, 100, 30), CARD, "left of the window");

    apply(&mut backend, &store, &state, |s| {
        s.promoted = None;
        s.clip = None;
    });
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 25, 40), RED, "settled: unclipped in-flow paint");
    assert_eq!(px(&pb, 180, 30), BLACK);
}

#[test]
fn promoted_child_of_scrolled_list_paints_and_hits_at_its_scrolled_box_and_bubbles_to_its_card() {
    // Root (padded 20) → `list` 200×100 scroller → [`filler` 200×60, `card` 200×50 (`Press`
    // target) → `thumb` 100×30 red (not a target), `tail` 200×400].
    let ids = std::cell::Cell::new([NodeId::NULL; 4]);
    let (mut backend, store, state) = mount(|tx| {
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(120.0))
            .padding_left(Length::points(20.0))
            .padding_top(Length::points(20.0));
        let [list, filler, card, thumb, tail] = std::array::from_fn(|_| tx.create());
        tx.edit::<Layout>(list)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(list).overflow_x(Overflow::Hidden).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(list);
        for (id, h) in [(filler, 60.0), (card, 50.0), (tail, 400.0)] {
            tx.edit::<Layout>(id).width(Length::points(200.0)).height(Length::points(h)).flex_shrink(0.0);
        }
        tx.edit::<Visual>(card).background(Rgba::rgb(CARD.0, CARD.1, CARD.2));
        tx.edit::<Interaction>(card).listeners(EventSet::one(InteractionEvent::Press));
        tx.edit::<Layout>(thumb).width(Length::points(100.0)).height(Length::points(30.0));
        tx.edit::<Visual>(thumb).background(Rgba::rgb(RED.0, RED.1, RED.2));
        tx.set_children(card, &[thumb]);
        tx.set_children(list, &[filler, card, tail]);
        tx.set_children(NodeId::ROOT, &[list]);
        ids.set([list, card, thumb, tail]);
    });
    let [list, card, thumb, tail] = ids.get();
    // The thumb's layout box is y 80..110; scrolled by 70 it paints at y 10..40, straddling the
    // list's top edge (y 20), over its card (y 10..60).
    assert_eq!(backend.set_scroll_offset(&store, list, 0.0, 70.0), (0.0, 70.0));
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 60, 30), RED);
    assert_eq!(px(&pb, 60, 15), BLACK, "in flow, the list clips the thumb's top");
    assert_eq!(backend.hit_test(&store, 60.0, 15.0), None);

    apply(&mut backend, &store, &state, |s| s.promoted = Some(thumb));
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 60, 15), RED, "promoted, the thumb escapes the list clip");
    assert_eq!(px(&pb, 60, 38), RED);
    assert_eq!(px(&pb, 60, 45), CARD, "its card stays in flow below it");
    assert_eq!(px(&pb, 60, 95), BLACK, "nothing paints at its unscrolled layout box");
    assert_eq!(backend.hit_test_any(&store, 60.0, 15.0), Some(thumb), "hits where it paints");
    assert_eq!(
        backend.hit_test(&store, 60.0, 15.0),
        Some(card),
        "a hit on the non-interactive promoted thumb bubbles to its logical card"
    );
    assert_eq!(backend.hit_test_any(&store, 60.0, 95.0), Some(tail));

    // Scrolling the list while promoted carries the thumb (no `OVERRIDE_RECT`): y 20..50.
    backend.set_scroll_offset(&store, list, 0.0, 60.0);
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 60, 22), RED);
    assert_eq!(px(&pb, 60, 48), RED);
    assert_eq!(px(&pb, 60, 53), CARD, "the box moved down by 10 with the scroll");
    assert_eq!(backend.hit_test_any(&store, 60.0, 48.0), Some(thumb));
    assert_eq!(backend.hit_test(&store, 60.0, 48.0), Some(card));

    apply(&mut backend, &store, &state, |s| s.promoted = None);
    backend.set_scroll_offset(&store, list, 0.0, 70.0);
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 60, 15), BLACK, "settled: clipped by the list again");
    assert_eq!(backend.hit_test(&store, 60.0, 15.0), None);
}

#[test]
fn clip_override_clips_hits_and_keeps_its_size_across_incremental_relayout() {
    let (mut backend, mut store, flyer, state) = setup();
    let clip = LayoutRect { x: 10.0, y: 5.0, width: 60.0, height: 30.0 };
    assert_eq!(backend.hit_test(&store, 25.0, 40.0), Some(flyer), "unclipped flyer hits");
    apply(&mut backend, &store, &state, |s| s.clip = Some((flyer, clip, 0.0)));
    assert_eq!(backend.hit_test(&store, 60.0, 40.0), Some(flyer), "inside the clip window");
    assert_eq!(backend.hit_test(&store, 25.0, 40.0), None, "left of the window");
    assert_eq!(backend.hit_test(&store, 60.0, 22.0), None, "above the window");
    assert_eq!(backend.hit_test(&store, 100.0, 40.0), None, "right of the window");

    // Relayout the flyer 200 → 100 wide: the clip rect keeps its own size and position.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(flyer).width(Length::points(100.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit");
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 35, 30), RED, "clip window's left edge");
    assert_eq!(px(&pb, 85, 50), RED, "clip window's bottom-right corner");
    assert_eq!(px(&pb, 95, 40), CARD, "right of the window");
    assert_eq!(px(&pb, 60, 58), CARD, "below the window");
    assert_eq!(backend.hit_test(&store, 85.0, 50.0), Some(flyer));
    assert_eq!(backend.hit_test(&store, 95.0, 40.0), None);
}

#[test]
fn non_finite_and_negative_clip_overrides_are_safe() {
    let (mut backend, store, flyer, state) = setup();
    let unclipped = render(&mut backend);
    for bad in [
        (LayoutRect { x: f32::NAN, y: 0.0, width: 50.0, height: 20.0 }, 0.0),
        (LayoutRect { x: 0.0, y: 0.0, width: f32::INFINITY, height: 20.0 }, 0.0),
        (LayoutRect { x: 0.0, y: 0.0, width: 50.0, height: 20.0 }, f32::NAN),
        (LayoutRect { x: 0.0, y: 0.0, width: 50.0, height: 20.0 }, f32::NEG_INFINITY),
    ] {
        apply(&mut backend, &store, &state, |s| s.clip = Some((flyer, bad.0, bad.1)));
        let pb = render(&mut backend);
        for (x, y) in [(30, 30), (100, 40), (139, 59)] {
            assert_eq!(px(&pb, x, y), px(&unclipped, x, y), "{bad:?} is ignored at ({x}, {y})");
        }
        assert_eq!(backend.hit_test(&store, 100.0, 40.0), Some(flyer), "{bad:?} does not clip hits");
    }

    // Negative sizes and radius clamp to an empty clip: nothing of the flyer paints or hits.
    let negative = LayoutRect { x: 10.0, y: 5.0, width: -60.0, height: -30.0 };
    apply(&mut backend, &store, &state, |s| s.clip = Some((flyer, negative, -4.0)));
    let pb = render(&mut backend);
    assert_eq!(px(&pb, 30, 30), CARD);
    assert_eq!(px(&pb, 25, 22), CARD);
    assert_eq!(backend.hit_test(&store, 30.0, 30.0), None);
}
