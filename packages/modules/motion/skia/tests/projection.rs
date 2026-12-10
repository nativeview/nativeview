//! Layout projection on `SkiaBackend` + `MotionDriver`, verified on rasterized pixels: a shared
//! element inside an `overflow: hidden` container paints outside that clip on frame 0 (top-layer
//! promotion) and returns inside it on settle; a reorder of `layout` boxes rasterizes exactly the
//! pre-commit frame on frame 0 (no flash); a `PreserveAspect` child stays square inside a
//! stretching parent; and active flights step with zero heap allocations.

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::{ColorRgba, FlexDirection, Key64, SurfaceId};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion::{
    write_layout_projection, LayoutAnimMode, LayoutProjection, SharedContentMode,
    SharedElementConfig,
};
use nativeview_motion_skia::MotionDriver;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::tables::{Layout, Overflow, Position, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

static SERIAL: Mutex<()> = Mutex::new(());

const W: u32 = 400;
const H: u32 = 300;
const CLEAR: ColorRgba = ColorRgba::rgb(0, 0, 0);
const DT: f32 = 1.0 / 120.0;

struct Scene {
    skia: SkiaBackend,
    store: NodeStore,
}

impl Scene {
    fn new() -> Self {
        let mut skia = SkiaBackend::new();
        skia.register_frame_hook(MotionDriver::new());
        skia.set_viewport(SurfaceId::ROOT, Viewport { width: W as f32, height: H as f32, scale_factor: 1.0 });
        Self { skia, store: NodeStore::new() }
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        let out = f(&mut tx);
        tx.commit_into(&mut changes);
        self.skia.commit(&self.store, &changes).expect("commit");
        out
    }

    fn raster(&self) -> PixelBuffer {
        let mut buf = PixelBuffer::new(W, H);
        self.skia.rasterize(&mut buf, CLEAR);
        buf
    }

    fn advance(&mut self, frames: usize) {
        for _ in 0..frames {
            self.skia.advance_animations(&self.store, DT);
        }
    }

    fn settle(&mut self) {
        let settled = (0..3000).any(|_| !self.skia.advance_animations(&self.store, DT) && !self.skia.needs_next_frame());
        assert!(settled, "never settled");
    }
}

fn rgb(buf: &PixelBuffer, x: u32, y: u32) -> (u8, u8, u8) {
    let p = buf.pixels()[(y * W + x) as usize];
    (((p >> 16) & 0xFF) as u8, ((p >> 8) & 0xFF) as u8, (p & 0xFF) as u8)
}

fn is_red(c: (u8, u8, u8)) -> bool {
    c.0 > 200 && c.1 < 60 && c.2 < 60
}

fn block(tx: &mut Transaction<'_>, w: f32, h: f32, color: Rgba) -> NodeId {
    let n = tx.create();
    tx.edit::<Layout>(n).width(Length::points(w)).height(Length::points(h)).flex_shrink(0.0);
    tx.edit::<Visual>(n).background(color);
    n
}

fn shared(key: &str, content: SharedContentMode) -> Option<LayoutProjection> {
    Some(LayoutProjection {
        layout_id: Key64::of(key),
        shared: SharedElementConfig::new().content(content),
        ..LayoutProjection::new(LayoutAnimMode::None)
    })
}

/// A thumbnail at (20, 20, 60, 60) and a clipping 100x100 box at (250, 180) that will host the
/// hero.
fn thumb_and_clip(s: &mut Scene, content: SharedContentMode) -> (NodeId, NodeId) {
    s.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(W as f32)).height(Length::points(H as f32));
        let thumb = block(tx, 60.0, 60.0, Rgba::rgb(230, 20, 20));
        tx.edit::<Layout>(thumb).position(Position::Absolute).inset_left(Length::points(20.0)).inset_top(Length::points(20.0));
        write_layout_projection(tx, thumb, shared("photo", content));
        let clip = block(tx, 100.0, 100.0, Rgba::rgb(20, 20, 80));
        tx.edit::<Layout>(clip).position(Position::Absolute).inset_left(Length::points(250.0)).inset_top(Length::points(180.0));
        tx.edit::<Visual>(clip).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
        tx.set_children(NodeId::ROOT, &[thumb, clip]);
        (thumb, clip)
    })
}

fn swap_in_hero(s: &mut Scene, thumb: NodeId, clip: NodeId, content: SharedContentMode) -> NodeId {
    s.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[clip]);
        tx.remove(thumb);
        let hero = block(tx, 160.0, 90.0, Rgba::rgb(230, 20, 20));
        write_layout_projection(tx, hero, shared("photo", content));
        tx.set_children(clip, &[hero]);
        hero
    })
}

#[test]
fn shared_element_paints_outside_its_clipping_parent_on_frame_zero_and_settles_inside_it() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Scene::new();
    let (thumb, clip) = thumb_and_clip(&mut s, SharedContentMode::ScaleCorrect);
    let before = s.raster();
    assert!(is_red(rgb(&before, 50, 50)), "thumbnail painted");
    swap_in_hero(&mut s, thumb, clip, SharedContentMode::ScaleCorrect);
    let frame0 = s.raster();
    assert!(is_red(rgb(&frame0, 50, 50)), "frame 0: the hero paints at the thumbnail, outside its clip");
    assert!(is_red(rgb(&frame0, 22, 22)) && is_red(rgb(&frame0, 78, 78)), "covers the thumbnail box");
    assert!(!is_red(rgb(&frame0, 300, 220)), "not yet at its laid-out box");
    s.advance(12);
    let mid = s.raster();
    let red_outside_clip = (0..250).step_by(5).any(|x| (0..180).step_by(5).any(|y| is_red(rgb(&mid, x, y))));
    assert!(red_outside_clip, "mid-flight the hero is still drawn outside the clip");
    s.settle();
    let done = s.raster();
    assert!(!is_red(rgb(&done, 50, 50)), "settled: nothing left at the source");
    assert!(is_red(rgb(&done, 300, 220)), "settled inside its parent");
    assert!(!is_red(rgb(&done, 360, 220)), "and clipped by it again (the hero is 160 wide)");
}

#[test]
fn clip_morph_never_stretches_the_image_and_clips_to_the_flying_rect() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Scene::new();
    let (thumb, clip) = thumb_and_clip(&mut s, SharedContentMode::ClipMorph);
    swap_in_hero(&mut s, thumb, clip, SharedContentMode::ClipMorph);
    let frame0 = s.raster();
    // The 160x90 hero is shown uniformly scaled and clipped to the 60x60 thumbnail box.
    assert!(is_red(rgb(&frame0, 21, 21)) && is_red(rgb(&frame0, 78, 78)));
    assert!(!is_red(rgb(&frame0, 85, 50)) && !is_red(rgb(&frame0, 15, 50)), "clipped to the 60 wide box");
}

#[test]
fn reordering_layout_boxes_rasterizes_the_previous_frame_on_frame_zero() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Scene::new();
    let (row, a, b) = s.commit(|tx| {
        let row = block(tx, 400.0, 100.0, Rgba::rgb(0, 0, 0));
        tx.edit::<Layout>(row).flex_direction(FlexDirection::Row);
        let a = block(tx, 120.0, 80.0, Rgba::rgb(230, 20, 20));
        let b = block(tx, 60.0, 40.0, Rgba::rgb(20, 200, 40));
        tx.edit::<Visual>(b).border_radius(8.0);
        for n in [a, b] {
            write_layout_projection(tx, n, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
        }
        tx.set_children(NodeId::ROOT, &[row]);
        tx.set_children(row, &[a, b]);
        (row, a, b)
    });
    let before = s.raster();
    s.commit(|tx| tx.set_children(row, &[b, a]));
    let frame0 = s.raster();
    let diff = before.pixels().iter().zip(frame0.pixels()).filter(|(p, q)| p != q).count();
    assert!(diff <= 8, "frame 0 matches the pre-commit frame ({diff} pixels differ: corner AA only)");
    s.advance(10);
    assert_ne!(s.raster().pixels(), before.pixels(), "then the boxes move");
    s.settle();
    let done = s.raster();
    assert!(is_red(rgb(&done, 100, 40)) && !is_red(rgb(&done, 20, 40)), "red now sits after green");
}

#[test]
fn preserve_aspect_child_stays_square_while_its_parent_stretches() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Scene::new();
    let (card, dot) = s.commit(|tx| {
        let card = block(tx, 100.0, 100.0, Rgba::rgb(20, 20, 80));
        write_layout_projection(tx, card, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
        let dot = block(tx, 20.0, 20.0, Rgba::rgb(230, 20, 20));
        tx.edit::<Layout>(dot).position(Position::Absolute).inset_left(Length::points(40.0)).inset_top(Length::points(40.0));
        write_layout_projection(tx, dot, Some(LayoutProjection::new(LayoutAnimMode::PreserveAspect)));
        tx.set_children(NodeId::ROOT, &[card]);
        tx.set_children(card, &[dot]);
        (card, dot)
    });
    let _ = dot;
    s.commit(|tx| {
        tx.edit::<Layout>(card).width(Length::points(380.0)).height(Length::points(60.0));
    });
    for frame in 0..30 {
        let buf = s.raster();
        let (mut x0, mut x1, mut y0, mut y1) = (W, 0, H, 0);
        for y in 0..H {
            for x in 0..W {
                if is_red(rgb(&buf, x, y)) {
                    (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
                }
            }
        }
        let (w, h) = (x1.saturating_sub(x0) + 1, y1.saturating_sub(y0) + 1);
        assert!(w.abs_diff(20) <= 1 && h.abs_diff(20) <= 1, "frame {frame}: dot is {w}x{h}");
        s.advance(1);
    }
}

#[test]
fn active_shared_flight_advances_with_zero_allocations() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Scene::new();
    let (thumb, clip) = thumb_and_clip(&mut s, SharedContentMode::ScaleCorrect);
    swap_in_hero(&mut s, thumb, clip, SharedContentMode::ScaleCorrect);
    s.advance(4);
    let (_, AllocStats { allocs: probe, .. }) = measure_allocs(|| black_box(vec![1u8; 64]));
    assert!(probe >= 1, "CountingAlloc must observe allocations");
    let (moving, AllocStats { allocs, .. }) = measure_allocs(|| {
        let mut moving = false;
        for _ in 0..12 {
            moving |= s.skia.advance_animations(&s.store, DT);
        }
        moving
    });
    assert!(moving, "still flying");
    assert_eq!(allocs, 0, "120 Hz projection frames allocate nothing");
}

#[test]
fn a_layout_id_added_without_relayout_still_lifts_the_flight_into_the_top_layer() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Scene::new();
    let (thumb, clip) = thumb_and_clip(&mut s, SharedContentMode::ScaleCorrect);
    // The hero is laid out inside the clip first, without a projection.
    let hero = s.commit(|tx| {
        let hero = block(tx, 160.0, 90.0, Rgba::rgb(230, 20, 20));
        tx.set_children(clip, &[hero]);
        hero
    });
    s.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[clip]);
        tx.remove(thumb);
    });
    // Only `nv.motion` changes now: no layout pass runs, the promotion still has to show.
    s.commit(|tx| write_layout_projection(tx, hero, shared("photo", SharedContentMode::ScaleCorrect)));
    let frame0 = s.raster();
    assert!(is_red(rgb(&frame0, 50, 50)), "the hero flies from the departed thumbnail, unclipped");
    s.settle();
    assert!(!is_red(rgb(&s.raster(), 50, 50)));
}

#[test]
fn reduced_motion_snaps_regular_transitions_alongside_projection_flights() {
    use nativeview_motion::{EasingCurve, Motion, TransitionProperty, TransitionSpec, Transitions};
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Scene::new();
    let (thumb, clip) = thumb_and_clip(&mut s, SharedContentMode::ScaleCorrect);
    let fader = s.commit(|tx| {
        let f = block(tx, 40.0, 40.0, Rgba::rgb(0, 0, 255));
        tx.edit::<Motion>(f).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 1000).easing(EasingCurve::Linear),
        ])));
        let kids = [tx.store().children(NodeId::ROOT), &[f]].concat();
        tx.set_children(NodeId::ROOT, &kids);
        f
    });
    s.commit(|tx| {
        tx.edit::<Visual>(fader).opacity(0.2);
    });
    swap_in_hero(&mut s, thumb, clip, SharedContentMode::ScaleCorrect);
    s.advance(3);
    s.skia.set_reduce_animations(&s.store, true);
    let style = s.skia.animated_style(&s.store, fader).expect("fader");
    assert!((style.opacity - 0.2).abs() < 1e-4, "the transition snapped too: {}", style.opacity);
    assert!(!s.skia.needs_next_frame(), "and the flight snapped");
    assert!(!is_red(rgb(&s.raster(), 50, 50)), "the hero sits in its clipped box");
}
