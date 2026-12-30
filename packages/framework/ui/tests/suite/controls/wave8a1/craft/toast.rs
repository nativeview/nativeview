//! Swiping a toast away in `ToastViewport`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::SizeClass;
use nativeview_tables::TouchAction;
use nativeview_tables::tables::{Interaction, Transform};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node};

use crate::common::UiHarness;

#[test]
fn toast_viewport_ui_reverse_swipe_rubber_band_and_dismiss_handoff() {
    let toast_id_slot: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let slot_cb = Rc::clone(&toast_id_slot);

    let mut h = UiHarness::new(move || {
        let sc = Rc::clone(&slot_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .children(AnyView::new((
                        Node::new().test_id("spawn-toast").on_press(move |_| {
                            let t = use_toast();
                            sc.set(Some(t.push(ToastOptions::new("Saved"))));
                        }),
                        ToastViewport::builder().test_id("tv").build(),
                    )))
                    .build(),
            ))
            .build()
    });

    // Desktop corner toast mode (`SizeClass::Expanded`): reverse swipe (-120px in LTR) uses
    // RubberBandSpec rising friction past the old 18px hard clamp and springs back without
    // dismissing!
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    h.press("spawn-toast");
    let tid = toast_id_slot.get().expect("toast spawned");
    let item_tid = format!("tv-item-{tid}");
    assert!(h.maybe_find(&item_tid).is_some());

    // Reverse swipe (-120px in LTR desktop corner) pulls smoothly with RubberBandSpec::APPLE
    // past the old 18px hard clamp and releases without dismissing!
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerDown,
        200.0,
        20.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        80.0,
        20.0,
        1,
        true,
    );
    let item_node = h.find(&item_tid);
    let tx_rev = h
        .surface
        .store()
        .try_row::<Transform>(item_node)
        .expect("toast transform")
        .translate_x();
    assert!(
        tx_rev < -18.0 && tx_rev > -40.0,
        "reverse swipe should rubber-band smoothly beyond 18px clamp (got {tx_rev})"
    );
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 80.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&item_tid).is_some(),
        "reverse-axis pull must spring back without dismissing"
    );

    // Dismiss-axis swipe (+100px in LTR desktop corner) commits dismissal.
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerDown,
        100.0,
        20.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        210.0,
        20.0,
        1,
        true,
    );
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 210.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&item_tid).is_none(),
        "dismiss-axis swipe past threshold must dismiss toast"
    );
}

#[test]
fn toast_viewport_vertical_reject_slop_and_button_swipe_guard() {
    let tid_slot: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let slot_cb = Rc::clone(&tid_slot);

    let mut h = UiHarness::new(move || {
        let sc = Rc::clone(&slot_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .children(AnyView::new((
                        Node::new().test_id("spawn").on_press(move |_| {
                            let t = use_toast();
                            sc.set(Some(t.push(ToastOptions::new("Guard test"))));
                        }),
                        ToastViewport::builder().test_id("tv").build(),
                    )))
                    .build(),
            ))
            .build()
    });

    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    h.press("spawn");
    let tid = tid_slot.get().expect("toast spawned");
    let item_tid = format!("tv-item-{tid}");
    let dismiss_tid = format!("tv-dismiss-{tid}");

    // 1. Sub-slop horizontal movement (< PAN_SLOP_PX = 4px) must NOT begin swipe or move toast.
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerDown,
        100.0,
        20.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        102.0,
        20.0,
        1,
        true,
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Transform>(h.find(&item_tid))
            .map_or(0.0, |t| t.translate_x()),
        0.0
    );
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 102.0, 20.0, 0, true);

    // 2. Vertical drag (`|dy| >= |dx|`) rejects horizontal swipe lock cleanly!
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerDown,
        100.0,
        20.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        102.0,
        60.0,
        1,
        true,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        220.0,
        60.0,
        1,
        true,
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Transform>(h.find(&item_tid))
            .map_or(0.0, |t| t.translate_x()),
        0.0,
        "vertical scroll gesture must not lock horizontal toast swipe"
    );
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 220.0, 60.0, 0, true);
    assert!(h.maybe_find(&item_tid).is_some());

    // 3. PointerDown on interactive Dismiss button stops propagation so dragging from button does
    //    NOT swipe the toast card.
    h.pointer_event(
        &dismiss_tid,
        InteractionEvent::PointerDown,
        10.0,
        10.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        180.0,
        10.0,
        1,
        true,
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Transform>(h.find(&item_tid))
            .map_or(0.0, |t| t.translate_x()),
        0.0,
        "drags starting on interactive dismiss button must not swipe toast"
    );
}

/// A harness with one toast in the corner of a large window, and the test id of its card.
fn corner_toast() -> (UiHarness, String) {
    let id: Rc<Cell<Option<u64>>> = Rc::default();
    let slot = Rc::clone(&id);
    let mut h = UiHarness::new(move || {
        let slot = Rc::clone(&slot);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .children(AnyView::new((
                        Node::new().test_id("show").on_press(move |_| {
                            let toasts = use_toast();
                            let next = ToastOptions::new("Saved").with_key("save");
                            slot.set(Some(toasts.push(next)));
                        }),
                        ToastViewport::builder().test_id("tv").build(),
                    )))
                    .build(),
            ))
            .build()
    });
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.press("show");
    let card = format!("tv-item-{}", id.get().expect("toast shown"));
    (h, card)
}

fn offset(h: &UiHarness, card: &str) -> f32 {
    h.surface
        .store()
        .try_row::<Transform>(h.find(card))
        .map_or(0.0, |t| t.translate_x())
}

/// The browser scrolls the page up and down over a toast and leaves sideways movement to it.
#[test]
fn a_finger_on_a_toast_scrolls_vertically_and_swipes_horizontally() {
    let (h, card) = corner_toast();
    let touch = h
        .surface
        .store()
        .try_row::<Interaction>(h.find(&card))
        .map(|i| i.touch_action());
    assert_eq!(touch, Some(TouchAction::PAN_Y));
}

#[test]
fn a_flick_dismisses_a_toast_but_not_after_the_finger_came_to_rest() {
    for (rests, is_dismissed) in [(false, true), (true, false)] {
        let (mut h, card) = corner_toast();
        h.pointer_event(&card, InteractionEvent::PointerDown, 100.0, 20.0, 1, false);
        h.pointer_event(&card, InteractionEvent::PointerMove, 120.0, 20.0, 1, true);
        h.pointer_event(&card, InteractionEvent::PointerMove, 140.0, 20.0, 1, true);
        if rests {
            // Half a second of 16 ms frames without a movement.
            for _ in 0..32 {
                let _ = h.next_ts();
            }
        }
        h.pointer_event(&card, InteractionEvent::PointerUp, 140.0, 20.0, 0, true);
        assert_eq!(
            h.maybe_find(&card).is_none(),
            is_dismissed,
            "rests: {rests}"
        );
    }
}

/// Other content in the same toast is nothing people meant to swipe away.
#[test]
fn a_toast_updated_under_the_finger_goes_back_and_stays() {
    let (mut h, card) = corner_toast();
    h.pointer_event(&card, InteractionEvent::PointerDown, 100.0, 20.0, 1, false);
    h.pointer_event(&card, InteractionEvent::PointerMove, 160.0, 20.0, 1, true);
    assert_eq!(offset(&h, &card), 60.0);
    h.press("show");
    h.pointer_event(&card, InteractionEvent::PointerMove, 180.0, 20.0, 1, true);
    assert_eq!(offset(&h, &card), 0.0);
    h.pointer_event(&card, InteractionEvent::PointerUp, 260.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some());

    // The next swipe works again.
    h.pointer_event(&card, InteractionEvent::PointerDown, 100.0, 20.0, 1, false);
    h.pointer_event(&card, InteractionEvent::PointerMove, 210.0, 20.0, 1, true);
    h.pointer_event(&card, InteractionEvent::PointerUp, 210.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_none());
}
