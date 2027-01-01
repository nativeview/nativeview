//! What holds the timer of the ready-made toast, with the pointer of a real scene.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, InteractionEvent};
use nativeview_engine::StoreBackend;
use nativeview_primitives::toast::{HOLD_REACH_PX, RESUME_MIN_MS};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_ui::components::toast::ToastController;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node};

use crate::common::UiHarness;

struct Shown {
    h: UiHarness,
    toasts: ToastController,
    card: String,
    dismiss: String,
}

/// One toast of four seconds in the corner, whose dismiss button is moved by `sticks_out` px past
/// the end of the card.
fn shown(sticks_out: f32) -> Shown {
    let slot: Rc<Cell<Option<(ToastController, u64)>>> = Rc::default();
    let out = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let dismiss = StyleSpec::Owned(Box::new(TypedStyle::new().margin_inline_end(-sticks_out)));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .render_viewport(false)
                    .children(AnyView::new((
                        Node::new().test_id("show").on_press(move |_| {
                            let toasts = use_toast();
                            let id = toasts.push(ToastOptions::new("Saved").with_duration_ms(Some(4_000)));
                            out.set(Some((toasts, id)));
                        }),
                        ToastViewport::builder()
                            .test_id("tv")
                            .slots(ToastSlots { dismiss, ..ToastSlots::default() })
                            .build(),
                    )))
                    .build(),
            ))
            .build()
    });
    h.press("show");
    let (toasts, id) = slot.get().expect("toast shown");
    let mut shown = Shown { h, toasts, card: format!("tv-item-{id}"), dismiss: format!("tv-dismiss-{id}") };
    shown.render();
    shown
}

impl Shown {
    /// Left, top, right and bottom of a node.
    fn rect(&self, test_id: &str) -> (f32, f32, f32, f32) {
        let r = self
            .h
            .backend
            .scene()
            .visual_rect_of(self.h.surface.store(), self.h.find(test_id))
            .expect("laid out");
        (r.x, r.y, r.x + r.width, r.y + r.height)
    }

    fn held_at(&mut self, x: f32, y: f32) -> bool {
        let (_, events) =
            self.h.backend.dispatch_mouse(self.h.surface.store(), InteractionEvent::PointerMove, x, y);
        self.h.dispatch_events(events.as_validated());
        self.render();
        self.held()
    }

    /// Commits, and hands the boxes to the app as a host does.
    fn render(&mut self) {
        self.h.render();
        let mut events = EventBatchBuf::new();
        self.h.backend.drain_events(&mut events);
        self.h.dispatch_events(events.as_validated());
        self.h.render();
    }

    fn held(&self) -> bool {
        self.h.surface.run_in_runtime(|| self.toasts.is_paused())
    }

    fn tick(&mut self, ms: u64) -> usize {
        let toasts = self.toasts;
        let gone = self.h.surface.run_in_runtime(|| toasts.tick(ms).len());
        self.h.render();
        gone
    }

    /// Nothing may vanish at once, and a second later the toast goes.
    fn expect_one_more_second(&mut self) {
        assert!(!self.held());
        assert_eq!(self.tick(RESUME_MIN_MS - 1), 0, "it must not vanish at once");
        assert_eq!(self.tick(1), 1);
    }
}

#[test]
fn the_timer_is_held_around_the_card_and_a_button_that_sticks_out() {
    let mut s = shown(20.0);
    let (left, top, right, bottom) = s.rect(&s.card.clone());
    let middle = (left + right) / 2.0;
    let near = HOLD_REACH_PX - 1.0;
    assert!(s.held_at(middle, (top + bottom) / 2.0));
    assert!(!s.held_at(10.0, 10.0));
    for (x, y) in [(middle, top - near), (middle, bottom + near), (left - near, bottom - 4.0)] {
        assert!(s.held_at(x, y), "beside the card at {x}, {y}");
    }
    assert!(!s.held_at(middle, top - near - 2.0));

    let (_, top, end, bottom) = s.rect(&s.dismiss.clone());
    assert!(end > right + 2.0, "the button sticks out");
    assert!(s.held_at(end + near, (top + bottom) / 2.0), "beside the button");
    assert!(!s.held_at(end + near + 2.0, (top + bottom) / 2.0));
}

#[test]
fn a_toast_that_had_almost_run_out_stays_a_second_after_the_pointer_or_the_focus_leaves() {
    let mut s = shown(0.0);
    let (left, top, ..) = s.rect(&s.card.clone());
    assert_eq!(s.tick(3_990), 0);
    assert!(s.held_at(left + 4.0, top + 4.0));
    assert_eq!(s.tick(60_000), 0);
    assert!(!s.held_at(10.0, 10.0));
    s.expect_one_more_second();

    let mut s = shown(0.0);
    assert_eq!(s.tick(3_990), 0);
    let dismiss = s.dismiss.clone();
    s.h.focus(&dismiss);
    assert_eq!(s.tick(60_000), 0);
    s.h.blur(&dismiss);
    s.expect_one_more_second();
}

#[test]
fn a_toast_that_had_almost_run_out_stays_a_second_after_a_swipe_lets_go_of_it() {
    for end in [InteractionEvent::PointerUp, InteractionEvent::PointerCancel] {
        let mut s = shown(0.0);
        assert_eq!(s.tick(3_990), 0);
        let card = s.card.clone();
        super::drag_moves(&mut s.h, &card, 100.0, &[130.0]);
        assert!(s.held(), "a swipe holds the timer");
        assert_eq!(s.tick(60_000), 0);
        for _ in 0..32 {
            let _ = s.h.next_ts();
        }
        s.h.pointer_event(&card, end, 130.0, 20.0, 0, true);
        assert!(s.h.maybe_find(&card).is_some(), "30 px do not dismiss it");
        s.expect_one_more_second();
    }
}

/// Pressing "Dismiss" with the mouse ends a toast under the pointer and with the focus in it.
#[test]
fn the_next_toast_runs_out_after_one_was_dismissed_by_a_press() {
    use nativeview_interop::traits::HostToolkit;
    let mut s = shown(0.0);
    let traits = s.h.traits.clone();
    s.h.surface.in_root_scope(|| traits.set::<HostToolkit>(HostToolkit::Skia));
    s.h.render();
    let (left, top, right, bottom) = s.rect(&s.dismiss.clone());
    let (x, y) = ((left + right) / 2.0, (top + bottom) / 2.0);
    let dismiss = s.dismiss.clone();
    assert!(s.held_at(x, y));
    s.h.focus(&dismiss);
    s.h.press(&dismiss);
    assert!(s.h.maybe_find(&dismiss).is_none());
    assert!(!s.held(), "nothing is there to hold");

    let toasts = s.toasts;
    s.h.surface.run_in_runtime(|| toasts.push(ToastOptions::new("Next").with_duration_ms(Some(200))));
    s.h.render();
    assert!(!s.held());
    s.h.advance_real_time(1_500);
    assert!(s.h.surface.run_in_runtime(|| toasts.is_empty()), "the next toast runs out");
}

/// The island clips its content, which does not matter to a distance.
#[test]
fn the_timer_is_held_beside_an_island() {
    let slot: Rc<Cell<Option<ToastController>>> = Rc::default();
    let out = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .presentation(ToastPresentation::Island)
                    .test_id("island")
                    .children(AnyView::new(Node::new().test_id("show").on_press(move |_| {
                        let toasts = use_toast();
                        toasts.push(ToastOptions::new("Saved").with_duration_ms(Some(4_000)));
                        out.set(Some(toasts));
                    })))
                    .build(),
            ))
            .build()
    });
    h.press("show");
    let toasts = slot.get().expect("toast shown");
    let mut s = Shown { h, toasts, card: "island-shell".into(), dismiss: String::new() };
    s.render();
    let (left, _, right, bottom) = s.rect(&s.card.clone());
    let middle = (left + right) / 2.0;
    assert!(s.held_at(middle, bottom + HOLD_REACH_PX - 1.0));
    assert!(!s.held_at(middle, bottom + HOLD_REACH_PX + 1.0));
}
