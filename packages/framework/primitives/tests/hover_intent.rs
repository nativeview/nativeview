//! `HoverIntent`: open delay, warm-group skip, close grace, and the safe-polygon corridor shared
//! by every hover-triggered overlay (tooltips, hover cards).

use nativeview_abi::{NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH};
use nativeview_primitives::hover_corridor::PointerSample;
use nativeview_primitives::hover_intent::{
    HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS, HoverIntent, HoverIntentAction as A,
    TOOLTIP_CLOSE_DELAY_MS, TOOLTIP_OPEN_DELAY_MS, is_hover_pointer,
};
use nativeview_primitives::positioning::Rect;

const TRIGGER: Rect = Rect::new(180.0, 30.0, 80.0, 28.0);
const CARD: Rect = Rect::new(100.0, 72.0, 280.0, 160.0);

fn us(ms: u64) -> u64 {
    ms * 1_000
}

fn open_card() -> HoverIntent {
    let mut s = HoverIntent::new(HOVER_CARD_OPEN_DELAY_MS, HOVER_CARD_CLOSE_DELAY_MS);
    assert_eq!(
        s.on_trigger_enter(1_000.0, None),
        A::ScheduleOpen(HOVER_CARD_OPEN_DELAY_MS)
    );
    assert_eq!(s.on_open_timer(), A::OpenNow);
    assert!(s.is_open);
    s
}

fn leave(s: &mut HoverIntent, x: f32, y: f32, t: u64) -> A {
    s.on_trigger_leave(PointerSample::mouse(x, y, us(t)), Some(TRIGGER), Some(CARD))
}

fn mv(s: &mut HoverIntent, x: f32, y: f32, t: u64) -> Option<A> {
    s.on_pointer_move(PointerSample::mouse(x, y, us(t)), Some(TRIGGER), Some(CARD))
}

#[test]
fn cold_hover_waits_for_open_delay_and_leaving_early_cancels() {
    let mut s = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(s.on_trigger_enter(1_000.0, None), A::ScheduleOpen(350));
    assert_eq!(leave(&mut s, 200.0, 20.0, 10), A::CancelTimers);
    assert_eq!(
        s.on_open_timer(),
        A::CancelTimers,
        "the open timer re-checks the pointer"
    );
    assert!(!s.is_open);
}

#[test]
fn zero_open_delay_opens_immediately() {
    let mut s = HoverIntent::new(0, 100);
    assert_eq!(s.on_trigger_enter(0.0, None), A::OpenNow);
    assert!(s.is_open);
    assert_eq!(
        s.on_trigger_enter(5.0, None),
        A::CancelTimers,
        "re-entering an open trigger"
    );
}

#[test]
fn warm_group_skips_the_delay_only_inside_the_window() {
    let mut warm = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(warm.on_trigger_enter(2_200.0, Some(2_000.0)), A::OpenNow);
    let mut edge = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        edge.on_trigger_enter(2_400.0, Some(2_000.0)),
        A::OpenNow,
        "window is inclusive"
    );
    let mut cold = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        cold.on_trigger_enter(2_401.0, Some(2_000.0)),
        A::ScheduleOpen(350)
    );
    // A clock that went backwards (or a NaN) is never warm.
    let mut back = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        back.on_trigger_enter(1_000.0, Some(2_000.0)),
        A::ScheduleOpen(350)
    );
    let mut nan = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        nan.on_trigger_enter(f64::NAN, Some(2_000.0)),
        A::ScheduleOpen(350)
    );
    let mut off = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    off.warm_window_ms = 0;
    assert_eq!(
        off.on_trigger_enter(2_100.0, Some(2_000.0)),
        A::ScheduleOpen(350)
    );
}

#[test]
fn diagonal_travel_across_the_gap_keeps_the_card_open() {
    let mut s = open_card();
    // Leave the trigger's bottom edge heading down-left toward the wide card.
    assert_eq!(leave(&mut s, 210.0, 58.0, 0), A::ScheduleClose(160));
    // Each step of progress inside the corridor restarts the grace.
    assert_eq!(mv(&mut s, 190.0, 62.0, 16), Some(A::ScheduleClose(160)));
    assert_eq!(mv(&mut s, 165.0, 67.0, 32), Some(A::ScheduleClose(160)));
    assert!(s.is_open);
    // Entering the card cancels the close.
    assert_eq!(mv(&mut s, 150.0, 80.0, 48), Some(A::CancelTimers));
    assert_eq!(s.on_content_enter(), A::CancelTimers);
    assert_eq!(
        s.on_close_timer(),
        A::CancelTimers,
        "a late close timer must not close"
    );
    assert!(s.is_open);
}

#[test]
fn moving_away_from_the_card_closes_at_once() {
    let mut s = open_card();
    assert_eq!(leave(&mut s, 210.0, 30.0, 0), A::ScheduleClose(160));
    assert_eq!(mv(&mut s, 210.0, 12.0, 16), Some(A::CloseNow));
    assert!(!s.is_open);
    assert_eq!(
        mv(&mut s, 210.0, 5.0, 32),
        None,
        "a closed intent ignores moves"
    );
}

#[test]
fn sideways_exit_out_of_the_corridor_closes() {
    let mut s = open_card();
    assert_eq!(leave(&mut s, 259.0, 58.0, 0), A::ScheduleClose(160));
    assert_eq!(mv(&mut s, 420.0, 40.0, 16), Some(A::CloseNow));
}

#[test]
fn dwelling_in_the_gap_closes_when_the_grace_expires() {
    let mut s = open_card();
    assert_eq!(leave(&mut s, 210.0, 58.0, 0), A::ScheduleClose(160));
    // Jitter inside the slop does not restart the grace.
    assert_eq!(mv(&mut s, 210.5, 58.5, 50), None);
    assert_eq!(s.on_close_timer(), A::CloseNow);
    assert!(!s.is_open);
}

#[test]
fn zero_close_delay_closes_on_leave() {
    let mut s = HoverIntent::new(0, 0);
    assert_eq!(s.on_trigger_enter(0.0, None), A::OpenNow);
    assert_eq!(leave(&mut s, 210.0, 58.0, 0), A::CloseNow);
    assert!(!s.is_open);
}

#[test]
fn leaving_the_content_schedules_the_grace_and_returning_to_the_trigger_keeps_it() {
    let mut s = open_card();
    assert_eq!(leave(&mut s, 210.0, 58.0, 0), A::ScheduleClose(160));
    assert_eq!(s.on_content_enter(), A::CancelTimers);
    assert_eq!(s.on_content_leave(), A::ScheduleClose(160));
    assert_eq!(s.on_trigger_enter(1_500.0, None), A::CancelTimers);
    assert_eq!(s.on_close_timer(), A::CancelTimers);
    assert!(s.is_open);
}

#[test]
fn keyboard_focus_opens_now_survives_pointer_leave_and_blur_closes() {
    let mut s = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(s.on_focus(), A::OpenNow);
    assert_eq!(s.on_trigger_enter(0.0, None), A::CancelTimers);
    assert_eq!(
        leave(&mut s, 200.0, 20.0, 0),
        A::CancelTimers,
        "focus keeps it open"
    );
    assert_eq!(s.on_close_timer(), A::CancelTimers);
    assert_eq!(s.on_blur(), A::CloseNow);
    assert!(!s.is_open);
}

#[test]
fn blur_while_hovered_keeps_the_content() {
    let mut s = open_card();
    assert_eq!(s.on_focus(), A::OpenNow);
    assert_eq!(s.on_blur(), A::CancelTimers);
    assert!(s.is_open);
}

#[test]
fn escape_closes_and_clears_every_reason() {
    let mut s = open_card();
    let _ = s.on_focus();
    let _ = s.on_content_enter();
    assert_eq!(s.on_dismiss(), A::CloseNow);
    assert!(!s.is_open && !s.reasons.any() && !s.corridor.is_active());
    // A hover after Escape starts cold again.
    assert_eq!(s.on_trigger_enter(9_000.0, None), A::ScheduleOpen(220));
}

#[test]
fn toggle_opens_and_closes_explicitly() {
    let mut s = HoverIntent::new(HOVER_CARD_OPEN_DELAY_MS, HOVER_CARD_CLOSE_DELAY_MS);
    assert_eq!(s.on_toggle(), A::OpenNow);
    assert!(s.is_open);
    assert_eq!(s.on_toggle(), A::CloseNow);
    assert!(!s.is_open);
}

#[test]
fn external_close_resets_reasons_and_corridor() {
    let mut s = open_card();
    assert_eq!(leave(&mut s, 210.0, 58.0, 0), A::ScheduleClose(160));
    assert!(s.corridor.is_active());
    s.sync_open(false);
    assert!(!s.is_open && !s.corridor.is_active() && !s.reasons.any());
    s.sync_open(true);
    assert!(s.is_open);
}

#[test]
fn touch_contacts_are_not_hover() {
    assert!(!is_hover_pointer(NV_POINTER_TYPE_TOUCH));
    assert!(is_hover_pointer(NV_POINTER_TYPE_MOUSE));
    assert!(is_hover_pointer(NV_POINTER_TYPE_PEN));
    // A touch sample reaching the corridor directly (pointer moved with a finger) closes.
    let mut s = open_card();
    assert_eq!(leave(&mut s, 210.0, 58.0, 0), A::ScheduleClose(160));
    assert_eq!(
        s.on_pointer_move(
            PointerSample::touch(200.0, 62.0, us(16)),
            Some(TRIGGER),
            Some(CARD)
        ),
        Some(A::CloseNow)
    );
}

#[test]
fn unmeasured_content_falls_back_to_the_grace_timer() {
    let mut s = open_card();
    assert_eq!(
        s.on_trigger_leave(PointerSample::mouse(210.0, 58.0, 0), Some(TRIGGER), None),
        A::ScheduleClose(160)
    );
    assert_eq!(
        s.on_pointer_move(
            PointerSample::mouse(200.0, 70.0, us(16)),
            Some(TRIGGER),
            None
        ),
        None,
        "without a card rect the corridor only dwells"
    );
    assert_eq!(s.on_close_timer(), A::CloseNow);
}
