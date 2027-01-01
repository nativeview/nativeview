//! What holds the timer of a toast ([`HOLD_REACH_PX`]), and how much of it is left afterwards
//! ([`RESUME_MIN_MS`]), with the pointer of a real scene.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, InteractionEvent, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport as Window};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Interaction, Position};
use nativeview_view::{AnyView, LazyChildren, Node, OptProp, ReactiveSurface, Show, Text};

use super::*;

/// A page with one button, and a card of 200 x 40 at (100, 100) whose close button of 24 x 24
/// sticks out by 12 px at the top right corner.
struct Scene {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    toasts: ToastController,
    page_presses: Rc<Cell<u32>>,
    frame: u64,
}

fn at(x: f32, y: f32, width: f32, height: f32) -> TypedStyle {
    TypedStyle::new()
        .position(Position::Absolute)
        .inset_left_px(x)
        .inset_top_px(y)
        .width_px(width)
        .height_px(height)
}

impl Scene {
    fn new(duration_ms: u64) -> Self {
        let slot: Rc<Cell<Option<ToastController>>> = Rc::default();
        let page_presses: Rc<Cell<u32>> = Rc::default();
        let (out, presses) = (Rc::clone(&slot), Rc::clone(&page_presses));
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            Provider::builder()
                .children(AnyView::new(LazyChildren(move || {
                    let toasts = use_toast_controller().expect("provider");
                    out.set(Some(toasts));
                    let id = toasts.push("Saved", None, ToastPriority::Polite, Some(duration_ms));
                    let card = move || {
                        let close = Close::builder()
                            .toast_id(id)
                            .test_id("close")
                            .nv_style(OptProp::Static(Some(at(188.0, -12.0, 24.0, 24.0))))
                            .children(AnyView::new(Text("×")))
                            .build();
                        Root::builder()
                            .test_id("card")
                            .nv_style(OptProp::Static(Some(
                                TypedStyle::new().width_px(200.0).height_px(40.0),
                            )))
                            .children(AnyView::new(close))
                            .build()
                    };
                    (
                        Node::new().style(at(0.0, 0.0, 400.0, 300.0)).child(
                            Node::new()
                                .test_id("page-button")
                                .style(at(40.0, 100.0, 56.0, 40.0))
                                .on_press(move |_| presses.set(presses.get() + 1)),
                        ),
                        Viewport::builder()
                            .test_id("viewport")
                            .nv_style(OptProp::Static(Some(
                                TypedStyle::new()
                                    .position(Position::Fixed)
                                    .inset_left_px(100.0)
                                    .inset_top_px(100.0),
                            )))
                            .children(AnyView::new(Show::new(move || !toasts.is_empty(), card)))
                            .build(),
                    )
                })))
                .build()
        });
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Window {
                width: 400.0,
                height: 300.0,
                scale_factor: 1.0,
            },
        );
        surface.commit_to(FrameId(1), &mut backend).expect("mount");
        let mut scene = Self {
            surface,
            backend,
            toasts: slot.get().expect("captured"),
            page_presses,
            frame: 1,
        };
        scene.render();
        scene
    }

    fn render(&mut self) {
        self.frame += 1;
        self.surface
            .commit_to(FrameId(self.frame), &mut self.backend)
            .expect("commit");
        // The boxes reach the app as layout events.
        let mut events = EventBatchBuf::new();
        self.backend.drain_events(&mut events);
        self.surface.dispatch_events(events.as_validated());
    }

    fn mouse(&mut self, kind: InteractionEvent, x: f32, y: f32) {
        let (_, events) = self
            .backend
            .dispatch_mouse(self.surface.store(), kind, x, y);
        self.surface.dispatch_events(events.as_validated());
        self.render();
    }

    fn touch(&mut self, kind: InteractionEvent, x: f32, y: f32, ts_us: u64) {
        let (_, events) = self
            .backend
            .dispatch_touch(self.surface.store(), kind, 7, x, y, ts_us);
        self.surface.dispatch_events(events.as_validated());
        self.render();
    }

    fn focus(&mut self, test_id: &str, focused: bool) {
        let node = self.surface.store().get_by_test_id(test_id).unwrap();
        let mut batch = EventBatchBuf::new();
        if focused {
            batch.push_focus(SurfaceId::ROOT, node, TimestampUs(1));
        } else {
            batch.push_blur(SurfaceId::ROOT, node, TimestampUs(1));
        }
        self.surface.dispatch_events(batch.as_validated());
        self.render();
    }

    /// Whether the timer stands still with the mouse at this point.
    fn held_at(&mut self, x: f32, y: f32) -> bool {
        self.mouse(InteractionEvent::PointerMove, x, y);
        self.held()
    }

    fn held(&self) -> bool {
        let toasts = self.toasts;
        self.surface.run_in_runtime(|| toasts.is_paused())
    }

    fn tick(&self, ms: u64) -> usize {
        let toasts = self.toasts;
        self.surface.run_in_runtime(|| toasts.tick(ms).len())
    }

    fn open(&self) -> usize {
        let toasts = self.toasts;
        self.surface.run_in_runtime(|| toasts.len())
    }
}

#[test]
fn the_timer_is_held_up_to_eight_pixels_beside_the_card() {
    let mut s = Scene::new(1_000);
    assert!(s.held_at(200.0, 120.0), "over the card");
    for (x, y) in [(200.0, 147.0), (200.0, 93.0), (307.0, 130.0), (97.5, 120.0)] {
        assert!(s.held_at(x, y), "a few pixels beside the card at {x}, {y}");
    }
    for (x, y) in [(200.0, 149.0), (200.0, 91.0), (309.0, 130.0), (150.0, 20.0)] {
        assert!(!s.held_at(x, y), "further away at {x}, {y}");
    }
}

#[test]
fn the_timer_is_held_beside_a_close_button_that_sticks_out() {
    let mut s = Scene::new(1_000);
    assert!(
        s.held_at(311.0, 89.0),
        "over the button, outside of the card"
    );
    for (x, y) in [(319.0, 95.0), (300.0, 81.0), (317.0, 83.0)] {
        assert!(s.held_at(x, y), "beside the button at {x}, {y}");
    }
    for (x, y) in [(321.0, 95.0), (300.0, 79.0)] {
        assert!(!s.held_at(x, y), "further away at {x}, {y}");
    }
}

/// The distance holds the timer. Nothing lies over the page, which keeps its clicks.
#[test]
fn the_page_keeps_its_clicks_right_up_to_the_card() {
    let mut s = Scene::new(1_000);
    assert!(s.held_at(94.0, 120.0));
    s.mouse(InteractionEvent::PointerDown, 94.0, 120.0);
    s.mouse(InteractionEvent::PointerUp, 94.0, 120.0);
    assert_eq!(s.page_presses.get(), 1);
    assert!(s.held());
    s.touch(InteractionEvent::PointerDown, 94.0, 120.0, 1_000);
    s.touch(InteractionEvent::PointerUp, 94.0, 120.0, 60_000);
    assert_eq!(s.page_presses.get(), 2);
    assert_eq!(s.open(), 1);
}

/// A finger does not hover: beside the card it holds nothing.
#[test]
fn a_finger_beside_the_card_does_not_hold_the_timer() {
    let mut s = Scene::new(1_000);
    s.touch(InteractionEvent::PointerDown, 94.0, 120.0, 1_000);
    s.touch(InteractionEvent::PointerMove, 95.0, 120.0, 20_000);
    assert!(!s.held());
}

#[test]
fn leaving_the_window_from_beside_the_card_lets_go_of_the_timer() {
    let mut s = Scene::new(1_000);
    assert!(s.held_at(200.0, 147.0));
    s.mouse(InteractionEvent::PointerLeave, 200.0, 147.0);
    assert!(!s.held());
}

/// The pointer is only followed while there is a card.
#[test]
fn nothing_listens_to_the_pointer_without_a_card() {
    let mut s = Scene::new(1_000);
    let listens = |s: &Scene| {
        s.surface
            .store()
            .try_row::<Interaction>(NodeId::ROOT)
            .is_some_and(|i| i.listeners().contains(InteractionEvent::PointerMove))
    };
    assert!(listens(&s));
    assert!(s.held_at(200.0, 147.0));
    assert_eq!(s.tick(0), 0);
    s.surface.run_in_runtime(|| {
        s.toasts.clear();
    });
    s.render();
    assert!(!listens(&s));
    assert!(!s.held(), "a card that is gone holds nothing");
}

#[test]
fn a_toast_that_had_almost_run_out_stays_a_second_after_the_pointer_leaves() {
    let mut s = Scene::new(4_000);
    assert_eq!(s.tick(3_990), 0);
    assert!(s.held_at(200.0, 120.0));
    assert_eq!(s.tick(60_000), 0, "held");
    assert!(!s.held_at(10.0, 10.0));
    assert_eq!(s.tick(RESUME_MIN_MS - 1), 0, "it must not vanish at once");
    assert_eq!(s.tick(1), 1);
}

#[test]
fn a_toast_that_had_almost_run_out_stays_a_second_after_the_focus_leaves() {
    let mut s = Scene::new(4_000);
    s.tick(3_990);
    s.focus("close", true);
    assert!(s.held());
    // The pointer passes by: the focus still holds, and nothing starts.
    assert!(s.held_at(200.0, 120.0));
    assert!(s.held_at(10.0, 10.0));
    assert_eq!(s.tick(60_000), 0);
    s.focus("close", false);
    assert!(!s.held());
    assert_eq!(s.tick(RESUME_MIN_MS - 1), 0);
    assert_eq!(s.tick(1), 1);
}

#[test]
fn a_finger_holds_the_timer_and_lets_go_of_it() {
    use InteractionEvent::{PointerCancel, PointerDown, PointerUp};
    for end in [PointerUp, PointerCancel] {
        let mut s = Scene::new(4_000);
        s.tick(3_990);
        s.touch(PointerDown, 200.0, 120.0, 1_000);
        assert!(s.held(), "a finger on the card");
        s.touch(end, 200.0, 120.0, 60_000);
        assert!(!s.held(), "no hover stays behind after {end:?}");
        assert_eq!(s.tick(RESUME_MIN_MS - 1), 0);
        assert_eq!(s.tick(1), 1);
    }
}

#[test]
fn resuming_gives_back_time_only_where_less_than_a_second_is_left() {
    let mut q = ToastQueue::<()>::new(5);
    q.push("long", None, ToastPriority::Polite, Some(10_000));
    q.push("short", None, ToastPriority::Polite, Some(4_000));
    q.push("blink", None, ToastPriority::Polite, Some(500));
    q.push("sticky", None, ToastPriority::Polite, None);
    q.tick(490);
    // Nothing was held, so there is nothing to give back.
    q.set_paused(false);
    assert_eq!(q.items()[2].elapsed_ms, 490);

    q.set_paused(true);
    q.set_paused(true);
    q.set_paused(false);
    let elapsed: Vec<u64> = q.items().iter().map(|t| t.elapsed_ms).collect();
    // A toast that is shorter than a second starts again and is never longer than it was asked to be.
    assert_eq!(elapsed, [490, 490, 0, 490]);

    q.tick(3_400);
    q.set_paused(true);
    q.set_paused(false);
    let elapsed: Vec<u64> = q.items().iter().map(|t| t.elapsed_ms).collect();
    assert_eq!(elapsed, [3_890, 3_000, 3_890]);
    assert_eq!(q.tick(RESUME_MIN_MS).len(), 1);
    assert_eq!(q.tick(60_000).len(), 1, "the sticky one stays");
    assert_eq!(q.len(), 1);
}
