//! Real gesture recognition from raw touches and the resulting compositor state.

use nativeview_abi::InteractionEvent::{PointerCancel, PointerDown, PointerMove, PointerUp};
use nativeview_motion_showcase::desktop::touch_path;
use nativeview_tables::tables::{Accessibility, AriaTriState, Visual};

use super::*;

impl Fx {
    fn swipe(&mut self, id: &str, dx: f32, dy: f32, fast: bool) {
        let (x, y) = center(self.rect(id));
        let (steps, hold) = if fast { (2, 0) } else { (8, 150) };
        drag_touch(
            &mut self.surface,
            &mut self.backend,
            (x, y),
            (x + dx, y + dy),
            steps,
            hold,
        );
    }

    fn expanded(&self, id: &str) -> bool {
        self.surface
            .store()
            .row::<Accessibility>(self.node(id).expect(id))
            .expanded()
            == Some(AriaTriState::True)
    }

    fn unread(&self, i: usize) -> bool {
        let id = self.node(&format!("inbox-unread-{i}")).expect("unread dot");
        self.surface.store().row::<Visual>(id).opacity() > 0.0
    }

    fn opacity(&self, id: &str) -> f32 {
        self.backend
            .scene()
            .effect_for_node(self.node(id).expect(id))
            .expect(id)
            .opacity
    }
}

#[test]
fn sheet_handle_tracks_vertical_drags_and_snaps_to_detents() {
    let mut fx = Fx::new();
    let (x, y) = center(fx.rect("sheet-handle"));
    let initial = fx.rect("sheet-panel").y;
    drag_touch(
        &mut fx.surface,
        &mut fx.backend,
        (x, y),
        (x, y - 64.0),
        8,
        150,
    );
    fx.frames(1);
    assert!((fx.rect("sheet-panel").y - initial + 64.0).abs() < 3.0);
    fx.settle();
    assert!(fx.rect("sheet-panel").y < initial);
}

#[test]
fn overdrag_and_reversal_catch_the_sheet_spring_without_an_intermediate_snap() {
    let mut fx = Fx::new();
    fx.png("gestures-rest");
    let summary = fx.rect("sheet-panel").y;
    fx.swipe("sheet-handle", 0.0, -180.0, false);
    fx.frames(1);
    let stretched = fx.rect("sheet-panel").y;
    assert!(stretched < summary - 68.0 && stretched > summary - 180.0);
    fx.settle();
    let top = fx.rect("sheet-panel").y;
    assert!((summary - top - 68.0).abs() < 1.0);
    fx.swipe("sheet-handle", 0.0, 25.0, true);
    fx.frames(2);
    let caught = fx.rect("sheet-panel").y;
    assert!(caught > top + 25.0 && caught < summary + 84.0);
    fx.swipe("sheet-handle", 0.0, -20.0, true);
    fx.settle();
    assert!((fx.rect("sheet-panel").y - top).abs() < 1.0);
    fx.press("sheet-backdrop");
    fx.settle();
    let stage = fx.rect("mc-sheet");
    assert!((fx.rect("sheet-panel").y - stage.y - stage.height).abs() < 1.0);
    fx.press("sheet-backdrop");
    fx.settle();
    assert_eq!(fx.rect("sheet-panel").y, summary);
}

#[test]
fn inbox_reveals_one_action_and_full_swipe_and_tap_apply_it_once() {
    let mut fx = Fx::new();
    let origin = fx.rect("inbox-row-0");
    fx.swipe("inbox-row-0", 90.0, 0.0, false);
    fx.frames(1);
    let reverse = fx.rect("inbox-row-0").x - origin.x;
    assert!(reverse > 0.0 && reverse < 90.0);
    fx.settle();
    assert_eq!(fx.rect("inbox-row-0").x, origin.x);
    fx.swipe("inbox-row-0", -58.0, 0.0, false);
    fx.settle();
    assert!(fx.expanded("inbox-row-0") && fx.unread(0));
    assert_eq!(
        fx.rect("inbox-row-0").x,
        origin.x - fx.rect("inbox-action-0").width
    );
    let sender = fx.rect("inbox-sender-0");
    assert!(
        sender.x >= origin.x,
        "revealing an action must not clip the sender"
    );
    fx.png("inbox-reveal");
    fx.swipe("inbox-row-1", -58.0, 0.0, false);
    fx.settle();
    assert!(!fx.expanded("inbox-row-0") && fx.expanded("inbox-row-1"));
    assert_eq!(fx.rect("inbox-row-0").x, origin.x);
    fx.press("inbox-action-1");
    fx.settle();
    assert!(!fx.unread(1) && !fx.expanded("inbox-row-1"));
    fx.swipe("inbox-row-0", -origin.width * 0.8, 0.0, false);
    fx.settle();
    assert!(!fx.unread(0) && !fx.expanded("inbox-row-0"));
    assert_eq!(fx.rect("inbox-row-0").x, origin.x);
}

#[test]
fn drag_back_and_os_cancel_never_apply_an_action_even_after_crossing_threshold() {
    let mut fx = Fx::new();
    let row = fx.rect("inbox-row-0");
    let start = (row.x + row.width * 0.9, center(row).1);
    let beyond = (row.x + row.width * 0.1, start.1);
    for (end, point) in [(PointerCancel, beyond), (PointerUp, start)] {
        touch_path(
            &mut fx.surface,
            &mut fx.backend,
            [
                (PointerDown, 0, start),
                (PointerMove, 20, beyond),
                (PointerMove, 60, point),
                (end, 250, point),
            ],
        );
        fx.settle();
        assert!(fx.unread(0) && !fx.expanded("inbox-row-0"));
        assert_eq!(fx.rect("inbox-row-0").x, row.x);
    }
}

#[test]
fn photo_tracks_from_the_local_edge_and_hands_off_to_cancel_or_flick() {
    let mut fx = Fx::new();
    let origin = fx.rect("photo-image");
    let (x, y) = center(fx.rect("photo-edge"));
    let point = (x + origin.width / 4.0, y);
    touch_path(
        &mut fx.surface,
        &mut fx.backend,
        [(PointerDown, 0, (x, y)), (PointerMove, 80, point)],
    );
    fx.frames(1);
    let image = fx.rect("photo-image");
    assert!(image.width < origin.width && image.width > origin.width * 0.8);
    assert!((center(image).0 - center(origin).0 - origin.width / 4.0).abs() < 1.0);
    assert!((fx.opacity("photo-dim") - 0.63).abs() < 0.01);
    fx.png("photo-scrub");
    touch_path(&mut fx.surface, &mut fx.backend, [(PointerUp, 300, point)]);
    fx.settle();
    assert!(fx.expanded("mc-photo"));
    assert_eq!(fx.rect("photo-image"), origin);
    fx.swipe("photo-edge", 38.0, 0.0, true);
    fx.settle();
    assert!(!fx.expanded("mc-photo"));
    assert_eq!(fx.opacity("photo-dim"), 0.0);
    fx.press("mc-photo");
    fx.settle();
    assert_eq!(fx.rect("photo-image"), origin);
    fx.swipe("photo-edge", origin.width * 0.6, 0.0, false);
    fx.settle();
    assert!(!fx.expanded("mc-photo"));
}

#[test]
fn switching_to_reduced_motion_preserves_gestures_and_only_fades_the_photo() {
    let mut fx = Fx::new();
    fx.backend.set_reduce_animations(fx.surface.store(), true);
    let initial = fx.rect("sheet-panel").y;
    fx.swipe("sheet-handle", 0.0, -50.0, false);
    fx.frames(1);
    assert!((fx.rect("sheet-panel").y - initial + 68.0).abs() < 1.0);
    fx.swipe("inbox-row-2", -fx.rect("mc-inbox").width * 0.8, 0.0, false);
    fx.frames(1);
    assert!(!fx.unread(2) && !fx.expanded("inbox-row-2"));
    let origin = fx.rect("photo-image");
    fx.press("mc-photo");
    fx.frames(3);
    assert_eq!(fx.rect("photo-image"), origin, "no spatial motion");
    let alpha = fx.opacity("photo-image");
    assert!(alpha > 0.0 && alpha < 1.0, "fade in progress: {alpha}");
    fx.settle();
    assert_eq!(fx.opacity("photo-image"), 0.0);
    fx.press("mc-photo");
    fx.settle();
    assert_eq!(fx.opacity("photo-image"), 1.0);
}

#[test]
fn rtl_moves_the_photo_edge_and_mirrors_reveal_without_swiping_on_the_wrong_edge() {
    use nativeview_abi::SurfaceId;
    use nativeview_motion::value::provide_motion_values;
    use nativeview_motion_showcase::app::MotionShowcaseApp;
    use nativeview_style::StyleEnv;
    use nativeview_view::ScopedTheme;

    let values = MotionValues::new();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        ScopedTheme::with_env(StyleEnv { is_rtl: true, ..Default::default() })
            .child(MotionShowcaseApp::new())
    });
    let mut fx = Fx::mount(values, surface);
    let row = fx.rect("inbox-row-0");
    fx.swipe("inbox-row-0", 60.0, 0.0, false);
    fx.settle();
    let action = fx.rect("inbox-action-0");
    assert_eq!(action.x, row.x);
    assert_eq!(fx.rect("inbox-row-0").x, action.x + action.width);
    fx.png("inbox-rtl");
    let viewer = fx.rect("mc-photo");
    let edge = fx.rect("photo-edge");
    assert_eq!(edge.x + edge.width, viewer.x + viewer.width);
    let wrong = (viewer.x + 8.0, center(viewer).1);
    drag_touch(&mut fx.surface, &mut fx.backend, wrong, (wrong.0 + 100.0, wrong.1), 4, 150);
    fx.settle();
    assert!(fx.expanded("mc-photo"));
    fx.swipe("photo-edge", -viewer.width * 0.6, 0.0, false);
    fx.settle();
    assert!(!fx.expanded("mc-photo"));
}
