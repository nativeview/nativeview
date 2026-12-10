//! CPU-raster pixel verification of paint-time `OVERRIDE_TOP_LAYER_PROMOTE` and
//! `OVERRIDE_CLIP_RECT` through a [`SkiaFrameHook`]: a promoted child of an `overflow: hidden`
//! card paints its full box past the card edge, settling clips it again, and a clip override
//! clips the child's pixels to a rounded sub-rect.

use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend, SkiaFrameHook, TargetsOf};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, Layout, Overflow, Visual, register_core_tables};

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

impl SkiaFrameHook for OverrideHook {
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

/// 300×120 black root, padded 20 → `card` (120×60, `overflow: hidden`) → `flyer` 200×40 red.
fn setup() -> (SkiaBackend<TaffyStoreLayout>, NodeStore, NodeId, Arc<Mutex<State>>) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let flyer = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(120.0))
            .padding_left(Length::points(20.0))
            .padding_top(Length::points(20.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
        let (card, flyer) = (tx.create(), tx.create());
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
        tx.set_children(card, &[flyer]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        flyer
    };
    let mut backend = SkiaBackend::with_layout_and_text_engine(
        TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 300.0, height: 120.0, scale_factor: 1.0 });
    let state = Arc::new(Mutex::new(State::default()));
    backend.register_frame_hook(OverrideHook(Arc::clone(&state)));
    backend.commit(&store, &changes).expect("commit");
    (backend, store, flyer, state)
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
