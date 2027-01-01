//! `HoverIntent` & `HoverGroupState`: open delay, warm-group peer handoff, instant vs. delayed
//! entrance classification, close grace, and the safe-polygon corridor shared by every
//! hover-triggered overlay (tooltips, hover cards).

use nativeview_abi::{NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH};
use nativeview_primitives::hover_corridor::PointerSample;
use nativeview_primitives::hover_intent::{
    HOVER_CARD_CLOSE_DELAY_MS, HOVER_CARD_OPEN_DELAY_MS, HoverGroupState, HoverIntent,
    HoverIntentAction as A, HoverIntentGroupConfig, HoverIntentKind, HoverOpenKind,
    TOOLTIP_CLOSE_DELAY_MS, TOOLTIP_OPEN_DELAY_MS, WarmGroupSnapshot, default_hover_intent_group,
    reset_warm_group,
};
use nativeview_primitives::pointer_near::is_hover_pointer;
use nativeview_primitives::positioning::Rect;

const TRIGGER: Rect = Rect::new(180.0, 30.0, 80.0, 28.0);
const CARD: Rect = Rect::new(100.0, 72.0, 280.0, 160.0);

fn us(ms: u64) -> u64 {
    ms * 1_000
}

fn open_card() -> HoverIntent {
    let mut s = HoverIntent::new(HOVER_CARD_OPEN_DELAY_MS, HOVER_CARD_CLOSE_DELAY_MS);
    assert_eq!(
        s.on_trigger_enter(1_000.0, WarmGroupSnapshot::cold()),
        A::ScheduleOpen(HOVER_CARD_OPEN_DELAY_MS)
    );
    assert_eq!(s.on_open_timer(), A::OpenNow);
    assert!(s.is_open);
    assert_eq!(s.open_kind, HoverOpenKind::Delayed);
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
    assert_eq!(
        s.on_trigger_enter(1_000.0, WarmGroupSnapshot::cold()),
        A::ScheduleOpen(350)
    );
    assert_eq!(leave(&mut s, 200.0, 20.0, 10), A::CancelTimers);
    assert_eq!(
        s.on_open_timer(),
        A::CancelTimers,
        "the open timer re-checks the pointer"
    );
    assert!(!s.is_open);
}

#[test]
fn zero_open_delay_opens_immediately_as_delayed_when_cold() {
    let mut s = HoverIntent::new(0, 100);
    assert_eq!(
        s.on_trigger_enter(0.0, WarmGroupSnapshot::cold()),
        A::OpenNow
    );
    assert!(s.is_open);
    assert_eq!(s.open_kind, HoverOpenKind::Delayed);
    assert_eq!(
        s.on_trigger_enter(5.0, WarmGroupSnapshot::cold()),
        A::CancelTimers,
        "re-entering an open trigger"
    );
}

#[test]
fn warm_group_skips_the_delay_and_marks_instant_only_inside_the_window() {
    let mut warm = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        warm.on_trigger_enter(2_200.0, WarmGroupSnapshot::closed_at(2_000.0)),
        A::OpenNow
    );
    assert_eq!(warm.open_kind, HoverOpenKind::Instant);

    let mut edge = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        edge.on_trigger_enter(2_400.0, WarmGroupSnapshot::closed_at(2_000.0)),
        A::OpenNow,
        "window is inclusive"
    );
    assert_eq!(edge.open_kind, HoverOpenKind::Instant);

    let mut cold = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        cold.on_trigger_enter(2_401.0, WarmGroupSnapshot::closed_at(2_000.0)),
        A::ScheduleOpen(350)
    );
    // A clock that went backwards (or a NaN) is never warm.
    let mut back = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        back.on_trigger_enter(1_000.0, WarmGroupSnapshot::closed_at(2_000.0)),
        A::ScheduleOpen(350)
    );
    let mut nan = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        nan.on_trigger_enter(f64::NAN, WarmGroupSnapshot::closed_at(2_000.0)),
        A::ScheduleOpen(350)
    );
    let mut off = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    off.warm_window_ms = 0;
    assert_eq!(
        off.on_trigger_enter(2_100.0, WarmGroupSnapshot::closed_at(2_000.0)),
        A::ScheduleOpen(350)
    );
    assert_eq!(
        off.on_trigger_enter(2_100.0, WarmGroupSnapshot::peer_open()),
        A::ScheduleOpen(350),
        "warm_window_ms == 0 also disables active-peer skip"
    );
}

#[test]
fn active_peer_handoff_opens_instantly_and_dismisses_previous_peer() {
    let mut group = HoverGroupState::new();
    let mut tip_a = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    let mut tip_b = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);

    // 1. Cold hover on A waits for open_delay_ms, then opens as Delayed (animated).
    assert_eq!(
        tip_a.on_trigger_enter(1_000.0, group.snapshot_for(1)),
        A::ScheduleOpen(350)
    );
    assert_eq!(tip_a.on_open_timer(), A::OpenNow);
    assert_eq!(tip_a.open_kind, HoverOpenKind::Delayed);
    assert_eq!(group.activate(1), None);

    // 2. Pointer leaves A (starts 100ms close grace; A is still open!) and enters B 5ms later.
    assert_eq!(leave(&mut tip_a, 250.0, 40.0, 1_360), A::ScheduleClose(100));
    assert!(tip_a.is_open, "A is still open during its close grace");
    assert!(group.snapshot_for(2).peer_open);
    assert!(!group.snapshot_for(1).peer_open, "self is not a peer");

    assert_eq!(
        tip_b.on_trigger_enter(1_365.0, group.snapshot_for(2)),
        A::OpenNow,
        "B skips delay while A is still open"
    );
    assert_eq!(
        tip_b.open_kind,
        HoverOpenKind::Instant,
        "B skips entrance animation on peer handoff"
    );
    // Activating B immediately tells the coordinator to close A.
    assert_eq!(group.activate(2), Some(1));
    assert_eq!(tip_a.on_peer_handoff_close(), A::CloseNow);
    assert!(!tip_a.is_open);

    // 3. Natural leave from B starts the warm window; re-entering A within 400ms is Instant.
    assert_eq!(leave(&mut tip_b, 250.0, 40.0, 1_500), A::ScheduleClose(100));
    assert_eq!(tip_b.on_close_timer(), A::CloseNow);
    group.deactivate(2, 1_600.0);

    assert_eq!(
        tip_a.on_trigger_enter(1_850.0, group.snapshot_for(1)),
        A::OpenNow
    );
    assert_eq!(tip_a.open_kind, HoverOpenKind::Instant);
    assert_eq!(group.activate(1), None);

    // 4. Explicit Escape dismiss cools the group so the next hover starts cold again.
    assert_eq!(tip_a.on_dismiss(), A::CloseNow);
    group.dismiss(1);
    assert_eq!(
        tip_b.on_trigger_enter(1_900.0, group.snapshot_for(2)),
        A::ScheduleOpen(350),
        "Escape clears warm state"
    );
}

#[test]
fn rapid_cold_sweep_across_siblings_never_warms_or_flashes() {
    let group = HoverGroupState::new();
    let mut tip_a = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    let mut tip_b = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);

    assert_eq!(
        tip_a.on_trigger_enter(100.0, group.snapshot_for(1)),
        A::ScheduleOpen(350)
    );
    assert_eq!(leave(&mut tip_a, 200.0, 40.0, 150), A::CancelTimers);
    assert_eq!(
        tip_b.on_trigger_enter(155.0, group.snapshot_for(2)),
        A::ScheduleOpen(350)
    );
    assert!(!tip_a.is_open && !tip_b.is_open);
}

#[test]
fn default_tooltip_and_hover_card_groups_are_isolated() {
    reset_warm_group();
    let tips = default_hover_intent_group(HoverIntentKind::Tooltip);
    let cards = default_hover_intent_group(HoverIntentKind::HoverCard);

    tips.deactivate(1, 1_000.0);
    assert_eq!(tips.snapshot(2).last_close_ms, Some(1_000.0));
    assert_eq!(
        cards.snapshot(3).last_close_ms,
        None,
        "closing a tooltip must not warm a hover card"
    );

    let cfg = HoverIntentGroupConfig::new()
        .with_open_delay_ms(500)
        .with_warm_window_ms(300);
    let custom = nativeview_primitives::HoverIntentGroup::new(cfg);
    assert_eq!(custom.resolve_timings(None, None, 350, 100), (500, 100, 300));
    assert_eq!(
        custom.resolve_timings(Some(120), Some(80), 350, 100),
        (120, 80, 300)
    );
    reset_warm_group();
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
    assert_eq!(
        s.on_trigger_enter(0.0, WarmGroupSnapshot::cold()),
        A::OpenNow
    );
    assert_eq!(leave(&mut s, 210.0, 58.0, 0), A::CloseNow);
    assert!(!s.is_open);
}

#[test]
fn leaving_the_content_schedules_the_grace_and_returning_to_the_trigger_keeps_it() {
    let mut s = open_card();
    assert_eq!(leave(&mut s, 210.0, 58.0, 0), A::ScheduleClose(160));
    assert_eq!(s.on_content_enter(), A::CancelTimers);
    assert_eq!(s.on_content_leave(), A::ScheduleClose(160));
    assert_eq!(
        s.on_trigger_enter(1_500.0, WarmGroupSnapshot::cold()),
        A::CancelTimers
    );
    assert_eq!(s.on_close_timer(), A::CancelTimers);
    assert!(s.is_open);
}

#[test]
fn keyboard_focus_opens_now_survives_pointer_leave_and_blur_closes() {
    let mut s = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(s.on_focus(100.0, WarmGroupSnapshot::cold()), A::OpenNow);
    assert_eq!(s.open_kind, HoverOpenKind::Delayed);
    assert_eq!(
        s.on_trigger_enter(110.0, WarmGroupSnapshot::cold()),
        A::CancelTimers
    );
    assert_eq!(
        leave(&mut s, 200.0, 20.0, 120),
        A::CancelTimers,
        "focus keeps it open"
    );
    assert_eq!(s.on_close_timer(), A::CancelTimers);
    assert_eq!(s.on_blur(), A::CloseNow);
    assert!(!s.is_open);

    // Tabbing immediately to a neighbor within the warm window opens Instant.
    let mut sibling = HoverIntent::new(TOOLTIP_OPEN_DELAY_MS, TOOLTIP_CLOSE_DELAY_MS);
    assert_eq!(
        sibling.on_focus(150.0, WarmGroupSnapshot::closed_at(130.0)),
        A::OpenNow
    );
    assert_eq!(sibling.open_kind, HoverOpenKind::Instant);
}

#[test]
fn blur_while_hovered_keeps_the_content() {
    let mut s = open_card();
    assert_eq!(
        s.on_focus(1_100.0, WarmGroupSnapshot::cold()),
        A::CancelTimers
    );
    assert_eq!(s.on_blur(), A::CancelTimers);
    assert!(s.is_open);
}

#[test]
fn escape_closes_and_clears_every_reason() {
    let mut s = open_card();
    let _ = s.on_focus(1_100.0, WarmGroupSnapshot::cold());
    let _ = s.on_content_enter();
    assert_eq!(s.on_dismiss(), A::CloseNow);
    assert!(!s.is_open && !s.reasons.any() && !s.corridor.is_active());
    // A hover after Escape starts cold again.
    assert_eq!(
        s.on_trigger_enter(9_000.0, WarmGroupSnapshot::cold()),
        A::ScheduleOpen(220)
    );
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

#[test]
fn a_scrolled_trigger_keeps_the_corridor_to_the_card_open() {
    // A trigger in a scrolled pane reports its place in the content. The card and the pointer are
    // in the space of the surface, so the way to the card must not depend on the trigger's place.
    let in_content = Some(Rect::new(TRIGGER.x, TRIGGER.y + 640.0, TRIGGER.width, TRIGGER.height));
    let mut s = open_card();
    let start = PointerSample::mouse(244.0, 57.0, 0);
    assert_eq!(s.on_trigger_leave(start, in_content, Some(CARD)), A::ScheduleClose(160));
    for step in 1..=4_u8 {
        let t = f32::from(step) / 5.0;
        let sample = PointerSample::mouse(244.0 - 102.0 * t, 57.0 + 15.0 * t, us(16 * u64::from(step)));
        assert_eq!(
            s.on_pointer_move(sample, in_content, Some(CARD)),
            Some(A::ScheduleClose(160)),
            "step {step}"
        );
    }
    assert_eq!(s.on_content_enter(), A::CancelTimers);
    assert!(s.is_open);
}
