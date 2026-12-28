//! DST mixed-length Week-view scaling, slot-selection bounds, and drag-to-minute parity regressions.

use nativeview_i18n::CalendarDate;

use crate::components::schedule::layout::split_events_for_range;
use crate::components::schedule::state::ScheduleState;
use crate::components::schedule::types::{
    DayTimeline, ScheduleAction, ScheduleDragMode, ScheduleEvent, ScheduleViewMode,
};

fn d(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate { year, month, day }
}

#[test]
fn dst_mixed_week_view_aligns_columns_and_clamps_slot_and_drag_bounds() {
    let mon = d(2026, 11, 2); // 23h spring-forward synthetic column
    let tue = d(2026, 11, 3); // 24h standard column
    let wed = d(2026, 11, 4); // 25h fall-back column
    let tls = [
        DayTimeline::spring_forward(mon, 120),
        DayTimeline::standard(tue),
        DayTimeline::fall_back(wed, 120),
    ];

    let events = vec![
        ScheduleEvent::timed("e23", "Noon23", mon, 12 * 60, 13 * 60),
        ScheduleEvent::timed("e24", "Noon24", tue, 12 * 60, 13 * 60),
        ScheduleEvent::timed("e25", "Noon25", wed, 12 * 60, 13 * 60),
        ScheduleEvent::timed("late23", "Late23", mon, 22 * 60, 23 * 60),
        ScheduleEvent::timed("late24", "Late24", tue, 23 * 60, 24 * 60),
        ScheduleEvent::timed("late25", "Late25", wed, 24 * 60, 25 * 60),
    ];

    let split = split_events_for_range(&events, &tls, 0, 24, 3);
    assert_eq!(split.timed_by_day.len(), 3);

    // Every day shares the 25h (1500m) grid span so 12:00..13:00 sits at 48.0%..52.0% in all 3 columns.
    for (day_idx, day_segs) in split.timed_by_day.iter().enumerate().take(3) {
        let noon = day_segs
            .iter()
            .find(|s| s.start_min == 720)
            .expect("noon segment");
        assert!(
            (noon.top_pct - 48.0).abs() < 1e-3,
            "day {day_idx} noon top_pct={} expected 48.0",
            noon.top_pct
        );
        assert!(
            (noon.height_pct - 4.0).abs() < 1e-3,
            "day {day_idx} noon height_pct={} expected 4.0",
            noon.height_pct
        );
    }

    // Shorter columns clamp cleanly inside their own day_minutes (92% for 23h, 96% for 24h, 100% for 25h).
    let late23 = split.timed_by_day[0].iter().find(|s| s.event_id == "late23").expect("late23");
    let late24 = split.timed_by_day[1].iter().find(|s| s.event_id == "late24").expect("late24");
    let late25 = split.timed_by_day[2].iter().find(|s| s.event_id == "late25").expect("late25");
    assert!(late23.top_pct + late23.height_pct <= 92.01);
    assert!(late24.top_pct + late24.height_pct <= 96.01);
    assert!((late25.top_pct + late25.height_pct - 100.0).abs() < 0.05);

    // Slot selection respects per-day DST bounds (clamps at 1380 on 23h day, allows up to 1500 on 25h day).
    let mut state = ScheduleState::new(mon, events);
    state.mode = ScheduleViewMode::Week;
    state.start_hour = 0;
    state.end_hour = 24;
    state.hour_height_px = 60.0;
    state.dst_overrides = vec![tls[0], tls[2]];

    state.begin_slot_select(mon, 1450);
    state.update_slot_select(1500);
    let slot23 = match state.commit_slot_select() {
        ScheduleAction::SlotSelected(s) => s,
        other => panic!("expected SlotSelected on 23h day, got {other:?}"),
    };
    assert_eq!(slot23.end_min, 1380, "23h day slot must clamp at 23:00 (1380m)");

    state.begin_slot_select(wed, 1440);
    state.update_slot_select(1500);
    let slot25 = match state.commit_slot_select() {
        ScheduleAction::SlotSelected(s) => s,
        other => panic!("expected SlotSelected on 25h day, got {other:?}"),
    };
    assert_eq!((slot25.start_min, slot25.end_min), (1440, 1500));

    // Drag-to-minute parity: pointer_y = 12 * hour_h maps to exact 12:00 (720m) across 23h, 24h, and 25h days.
    for target in [mon, tue, wed] {
        assert!(state.begin_drag("e24", ScheduleDragMode::Move, 0));
        state.update_drag(target, 12.0 * 60.0, 0.0, 2000.0, false);
        let sess = state.drag_session.as_ref().expect("active drag");
        assert_eq!(sess.preview_start_min, 720, "12*hour_h must map to 720m on {target:?}");
        assert_eq!(sess.preview_end_min, 780);
        state.cancel_drag();
    }

    // Dragging to 24 * hour_h on 25h day lands at 1440..1500; on 23h day clamps cleanly to 1320..1380.
    assert!(state.begin_drag("e24", ScheduleDragMode::Move, 0));
    state.update_drag(wed, 24.0 * 60.0, 0.0, 2000.0, false);
    let sess25 = state.drag_session.as_ref().expect("drag on 25h");
    assert_eq!((sess25.preview_start_min, sess25.preview_end_min), (1440, 1500));
    state.update_drag(mon, 24.0 * 60.0, 0.0, 2000.0, false);
    let sess23 = state.drag_session.as_ref().expect("drag on 23h");
    assert_eq!((sess23.preview_start_min, sess23.preview_end_min), (1320, 1380));
    state.cancel_drag();
}
