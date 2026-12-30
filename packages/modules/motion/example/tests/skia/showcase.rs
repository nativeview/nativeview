//! Pixel and scene checks of the `Presence`, shared element, and drag / `Timeline` cards on CPU
//! Skia (`MotionDriver` + `MotionValueHook` + the gesture engine). With `NV_MOTION_QA_DIR`
//! set, each scenario also writes `nv-motion-qa-skia-*.png` frames for visual inspection.

use nativeview_abi::FrameId;
use nativeview_backend_skia::{CpuSkiaSurface, SkiaBackend};
use nativeview_backend_skia_desktop::dispatch_layout_events;
use nativeview_motion::MotionValues;
use nativeview_motion_showcase::create_showcase_surface;
use nativeview_motion_showcase::desktop::{
    advance_frames, create_headless_motion_backend, drag_touch, press_test_id, rect_of, render_full_rgba,
    render_test_id_interior, write_qa_png, StageFrame, WINDOW_WIDTH,
};
use nativeview_motion_showcase::drag_timeline_card::{BARS, DETENTS, KNOB};
use nativeview_motion_showcase::shared_elements_card::PHOTOS;
use nativeview_view::ReactiveSurface;

/// A headless showcase with its keyframe tiles stopped, so only the card under test animates.
struct Fx {
    surface: ReactiveSurface,
    backend: SkiaBackend,
    cpu: CpuSkiaSurface,
    frame: FrameId,
}

impl Fx {
    fn new() -> Self {
        let values = MotionValues::new();
        Self::mount(values, create_showcase_surface(values))
    }

    fn mount(values: MotionValues, surface: ReactiveSurface) -> Self {
        let (backend, cpu) = create_headless_motion_backend(values).expect("headless backend");
        let mut fx = Self { surface, backend, cpu, frame: FrameId(1) };
        fx.commit();
        fx.press("kf-toggle-play");
        fx.settle();
        fx
    }

    /// Reconciles and commits (exit settles and other reactive updates land here) without
    /// rasterizing.
    fn commit(&mut self) {
        self.surface.commit_to(self.frame, &mut self.backend).expect("commit");
        self.frame = self.frame.next();
        dispatch_layout_events(&mut self.surface, &mut self.backend);
    }

    fn press(&mut self, id: &str) {
        let _ = press_test_id(&mut self.surface, id).expect(id);
        self.commit();
    }

    /// The full framebuffer.
    fn full(&mut self) -> Frame {
        let rgba = render_full_rgba(&mut self.surface, &mut self.backend, &mut self.cpu, self.frame).expect("render");
        self.frame = self.frame.next();
        Frame(rgba)
    }

    fn node(&self, id: &str) -> Option<nativeview_abi::NodeId> {
        use nativeview_tables::TestIdExt;
        self.surface.store().find_by_test_id(id)
    }

    fn crop(&mut self, id: &str) -> StageFrame {
        let out = render_test_id_interior(&mut self.surface, &mut self.backend, &mut self.cpu, self.frame, id).expect(id);
        self.frame = self.frame.next();
        out
    }

    fn frames(&mut self, n: u32) -> bool {
        let active = advance_frames(&self.surface, &mut self.backend, n);
        self.commit();
        active
    }

    #[track_caller]
    fn settle(&mut self) {
        for _ in 0..900 {
            let active = advance_frames(&self.surface, &mut self.backend, 1);
            self.commit();
            if !active && !self.backend.needs_next_frame() {
                break;
            }
        }
        assert!(!self.backend.needs_next_frame(), "animations settle and the backend idles");
    }

    fn png(&mut self, name: &str) {
        write_qa_png(&mut self.surface, &mut self.backend, &mut self.cpu, self.frame, name).expect("QA PNG");
        self.frame = self.frame.next();
    }

    fn exists(&self, id: &str) -> bool {
        self.node(id).is_some()
    }

    fn rect(&self, id: &str) -> nativeview_engine::LayoutRect {
        rect_of(&self.surface, &self.backend, id).expect(id)
    }
}

/// Straight RGBA8 framebuffer `WINDOW_WIDTH` pixels wide.
struct Frame(Vec<u8>);

impl Frame {
    fn px(&self, x: f32, y: f32) -> [u8; 3] {
        let i = ((y as usize) * WINDOW_WIDTH as usize + x as usize) * 4;
        [self.0[i], self.0[i + 1], self.0[i + 2]]
    }

    /// First and last x in `[x0, x1)` on row `y` whose color is within 12 of `c`.
    fn run(&self, y: f32, x0: f32, x1: f32, c: [u8; 3]) -> Option<(f32, f32)> {
        let hit = |x: u32| near(self.px(x as f32, y), c);
        let xs: Vec<u32> = (x0 as u32..x1 as u32).filter(|&x| hit(x)).collect();
        Some((*xs.first()? as f32, *xs.last()? as f32))
    }

    /// Rows in `[y0, y1)` of column `x` whose color is within 12 of `c`.
    fn column_count(&self, x: f32, y0: f32, y1: f32, c: [u8; 3]) -> u32 {
        (y0 as u32..y1 as u32).filter(|&y| near(self.px(x, y as f32), c)).count() as u32
    }
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(&p, q)| p.abs_diff(q) <= 12)
}

fn rgb(c: nativeview_abi::ColorRgba) -> [u8; 3] {
    [c.r, c.g, c.b]
}

fn center(r: nativeview_engine::LayoutRect) -> (f32, f32) {
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

const PILL: [u8; 3] = [37, 99, 235];
const BAR: [u8; 3] = [168, 85, 247];

#[test]
fn presence_exits_reenter_mid_exit_and_follow_the_mode() {
    let mut fx = Fx::new();
    fx.png("presence-rest");
    let panel = fx.node("presence-panel").expect("panel mounted");
    let rest = fx.crop("presence-panel-slot");

    // Sync: the panel exits while the placeholder enters next to it.
    fx.press("presence-toggle");
    fx.frames(8);
    fx.png("presence-mid-exit");
    assert!(fx.exists("presence-panel") && fx.exists("presence-placeholder"), "both animate at once");
    let mid = fx.crop("presence-panel-slot");
    assert_ne!(mid, rest);
    // Showing it again mid-exit cancels the removal: the same node animates back.
    fx.press("presence-toggle");
    fx.frames(4);
    fx.png("presence-reenter");
    assert_eq!(fx.node("presence-panel"), Some(panel), "re-entry keeps the exiting node");
    fx.settle();
    assert!(!fx.exists("presence-placeholder"), "the placeholder finished its exit");
    assert_eq!(fx.crop("presence-panel-slot"), rest, "back at the authored pose");

    // Wait: the placeholder mounts only after the panel's exit settled.
    fx.press("presence-mode-wait");
    fx.settle();
    fx.press("presence-toggle");
    fx.frames(6);
    assert!(fx.exists("presence-panel") && !fx.exists("presence-placeholder"), "the entry waits for the exit");
    fx.settle();
    assert!(!fx.exists("presence-panel") && fx.exists("presence-placeholder"));
    fx.press("presence-toggle");
    fx.settle();

    // PopLayout: a removed chip leaves the flow at once, so its neighbor reflows while it exits.
    fx.press("presence-mode-pop");
    fx.settle();
    let chip2 = fx.rect("presence-chip-2");
    fx.press("presence-remove");
    fx.frames(2);
    assert!(fx.exists("presence-chip-1"), "the removed chip is still exiting");
    assert!(fx.rect("presence-chip-2").x < chip2.x, "the neighbor reflowed into its slot");
    fx.png("presence-pop-layout");
    fx.settle();
    assert!(!fx.exists("presence-chip-1"));
    fx.press("presence-add");
    fx.frames(3);
    assert!(fx.exists("presence-chip-4"), "added chips enter");
    fx.settle();
}

#[test]
fn shared_photo_escapes_the_clipped_strip_without_a_frame_zero_flash() {
    let mut fx = Fx::new();
    let photo = rgb(PHOTOS[1]);
    let (tile, strip, slot) = (fx.rect("shared-tile-1"), fx.rect("shared-strip"), fx.rect("shared-detail-slot"));
    fx.press("shared-tile-1");
    fx.png("shared-frame0");
    // `rect_of` is the painted box (the flight's on frame 0); the slot centers the detail.
    let f0 = fx.full();
    let (dx, dy) = center(slot);
    assert!(!near(f0.px(dx, dy), photo), "frame 0 paints nothing at the destination");
    let (tx, ty) = center(tile);
    assert!(near(f0.px(tx, ty), photo), "frame 0 shows the photo at the tile");

    fx.frames(6);
    fx.png("shared-mid");
    let mid = fx.full();
    // Between the strip's clip edge and the detail slot: only a top-layer flight paints here.
    let gap_x = strip.x + strip.width + 8.0;
    assert!(gap_x < slot.x + 10.0);
    let row = mid.run(ty, strip.x + strip.width - 20.0, slot.x + slot.width, photo).expect("photo in flight");
    assert!(row.0 < strip.x + strip.width && row.1 > strip.x + strip.width + 4.0, "the flight crosses the clip edge: {row:?}");
    assert!(!near(mid.px(tx, ty), photo), "Morph hides the source tile while it flies");

    fx.settle();
    fx.png("shared-open");
    let open = fx.full();
    assert!(near(open.px(dx, dy), photo), "the detail rests in its slot");
    // Closing flies back into the strip.
    fx.press("shared-detail");
    fx.frames(5);
    let back = fx.full();
    assert!(back.run(ty, strip.x + strip.width, slot.x + slot.width, photo).is_some(), "closing flies back over the clip edge");
    fx.settle();
    let closed = fx.full();
    assert!(near(closed.px(tx, ty), photo) && !fx.exists("shared-detail"));
}

#[test]
fn tab_pill_retargets_mid_flight_under_the_labels() {
    let mut fx = Fx::new();
    let tabs: Vec<_> = (0..3).map(|i| fx.rect(&format!("shared-tab-{i}"))).collect();
    let y = center(tabs[0]).1;
    let pill_center = |f: &Frame| f.run(y, tabs[0].x, tabs[2].x + tabs[2].width, PILL).map(|(a, b)| (a + b) / 2.0);
    let start = pill_center(&fx.full()).expect("pill");
    assert!((start - center(tabs[0]).0).abs() < 2.0);

    fx.press("shared-tab-1");
    fx.frames(4);
    fx.press("shared-tab-2");
    let mut last = pill_center(&fx.full()).expect("pill");
    assert!(last > start + 4.0 && last < center(tabs[1]).0 + 10.0, "interrupted on its way to B: {last}");
    let mut frames = 0;
    while fx.frames(1) {
        let x = pill_center(&fx.full()).expect("pill");
        assert!(x >= last - 6.0 && x - last < 40.0, "continuous motion toward C: {last} -> {x}");
        if frames == 3 {
            fx.png("tabs-mid");
            // The label of the tab the pill passes stays readable (painted above it): the pill
            // covers the tab's center, and its span there mixes pill and label pixels.
            let label = fx.full();
            let (lx, ly) = center(fx.rect("shared-tab-1"));
            let (a, b) = label.run(ly, tabs[0].x, tabs[2].x + tabs[2].width, PILL).expect("pill on the label row");
            assert!(a <= lx && lx <= b, "the pill covers tab B's center: {a}..{b} vs {lx}");
            let near_pill = |x: u32| near(label.px(x as f32, ly), PILL);
            let (pill_px, other_px) = (a as u32..=b as u32).fold((0u32, 0u32), |(p, o), x| if near_pill(x) { (p + 1, o) } else { (p, o + 1) });
            assert!(pill_px > 0 && other_px > 0, "label pixels over the pill: {pill_px} pill / {other_px} label");
        }
        last = x;
        frames += 1;
    }
    assert!(frames > 5);
    fx.settle();
    let end = pill_center(&fx.full()).expect("pill");
    assert!((end - center(tabs[2]).0).abs() < 2.0, "rests on C: {end}");
}

#[test]
fn timeline_staggers_bars_and_stop_freezes_them() {
    let mut fx = Fx::new();
    let bars: Vec<_> = (0..BARS).map(|i| fx.rect(&format!("tl-bar-{i}"))).collect();
    let row = fx.rect("tl-bars");
    let height = |f: &Frame, i: usize| f.column_count(center(bars[i]).0, row.y, row.y + row.height, BAR);
    let rest = fx.full();
    let rest_h = height(&rest, 0);
    assert!((rest_h as f32 - 16.0).abs() <= 2.0, "rest scale 0.25 of 64 px: {rest_h}");

    fx.press("tl-play");
    fx.frames(9);
    fx.png("timeline-mid");
    let early = fx.full();
    assert!(height(&early, 0) > height(&early, BARS - 1) + 8, "the first bar leads the stagger");
    fx.frames(30);
    let risen = fx.full();
    assert!((0..BARS).all(|i| height(&risen, i) > rest_h + 12), "every bar rose");
    // Stop freezes the bars where they are.
    fx.press("tl-stop");
    let stopped = fx.full();
    fx.frames(20);
    let later = fx.full();
    assert!((0..BARS).all(|i| height(&stopped, i) == height(&later, i)), "stopped bars hold");
    assert!(!fx.backend.needs_next_frame());
    // Playing again runs the whole choreography back to rest.
    fx.press("tl-play");
    fx.settle();
    let done = fx.full();
    assert!((0..BARS).all(|i| height(&done, i).abs_diff(rest_h) <= 1), "back at rest");
}

#[test]
fn drag_rubber_bands_and_snaps_to_detents() {
    let mut fx = Fx::new();
    let knob = fx.rect("drag-knob");
    let y = knob.y + KNOB / 2.0;
    let node = fx.node("drag-knob").expect("knob");
    // The knob's painted translation (the drag's motion value).
    let knob_x = |fx: &mut Fx| {
        fx.backend.scene().local_transform_for_node(node).map_or(0.0, |t| t.translate_x)
    };

    // A slow drag to +150 that stops before lifting settles on the nearest detent (120).
    drag_touch(&mut fx.surface, &mut fx.backend, (knob.x + 20.0, y), (knob.x + 170.0, y), 10, 150);
    fx.frames(1);
    fx.png("drag-release");
    assert!((knob_x(&mut fx) - 150.0).abs() < 3.0, "follows the finger");
    fx.settle();
    fx.png("drag-settled");
    assert!((knob_x(&mut fx) - DETENTS[1]).abs() < 1.5, "snapped to the middle detent");

    // Dragging 200 px past the end only overshoots a little (rubber band) and springs back.
    let from = knob.x + 20.0 + DETENTS[1];
    drag_touch(&mut fx.surface, &mut fx.backend, (from, y), (from + 320.0, y), 12, 150);
    fx.frames(1);
    let over = knob_x(&mut fx);
    // The finger is 200 px past the end; the knob follows at a fraction of that.
    assert!(over > DETENTS[2] + 4.0 && over < DETENTS[2] + 0.6 * 200.0, "resisted overscroll: {over}");
    fx.settle();
    assert!((knob_x(&mut fx) - DETENTS[2]).abs() < 1.5, "springs back to the end detent");

    // A quick flick toward the start carries momentum past the middle detent to the first one.
    let from = knob.x + 20.0 + DETENTS[2];
    drag_touch(&mut fx.surface, &mut fx.backend, (from, y), (from - 70.0, y), 3, 0);
    fx.settle();
    assert!((knob_x(&mut fx) - DETENTS[0]).abs() < 1.5, "momentum projects onto the first detent");
}

/// Rows of `crop` with any pixel brighter than the card background (glyph ink).
fn ink_rows(crop: &StageFrame) -> Vec<u32> {
    (0..crop.height)
        .filter(|&y| {
            (0..crop.width).any(|x| {
                let i = ((y * crop.width + x) * 4) as usize;
                crop.rgba[i..i + 3].iter().any(|&c| c > 140)
            })
        })
        .collect()
}

#[test]
fn rolling_balance_moves_changed_digits_and_settles_on_the_new_amount() {
    let mut fx = Fx::new();
    let rest = fx.crop("content-balance");
    assert!(!ink_rows(&rest).is_empty(), "the balance is drawn");
    fx.png("content-0-rest");

    // £32.50 → £35.00: three digits roll up, staggered from the right.
    fx.press("content-add");
    fx.frames(4);
    let early = fx.crop("content-balance");
    fx.png("content-1-early");
    fx.frames(4);
    let mid = fx.crop("content-balance");
    fx.png("content-2-mid");
    assert_ne!(early.rgba, rest.rgba, "digits move on the first frames");
    assert_ne!(mid.rgba, early.rgba, "and keep moving");
    fx.settle();
    let done = fx.crop("content-balance");
    fx.png("content-3-done");
    assert_ne!(done.rgba, rest.rgba, "a new amount");
    assert_eq!(ink_rows(&done), ink_rows(&rest), "settled digits sit on the same lines as before");

    // £999.99 → £1,000.00: a digit and the grouping separator appear, the others roll.
    fx.press("content-almost");
    fx.settle();
    let before = fx.rect("content-balance");
    fx.press("content-add-penny");
    fx.frames(6);
    fx.png("content-4-grouping-mid");
    fx.settle();
    fx.png("content-5-grouping-done");
    let after = fx.rect("content-balance");
    assert!(after.width > before.width, "two more characters: {before:?} → {after:?}");
}

#[path = "gestures.rs"]
mod gestures;
