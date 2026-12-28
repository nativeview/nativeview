use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_i18n::{CalendarDate, LocaleId};
use nativeview_tables::TestIdExt;
use nativeview_view::{ReactiveSurface, view};

use super::drag::compute_drag_preview;
use super::layout::{
    RawTimedSegment, layout_agenda, layout_month_weeks, partition_day_overlaps,
    split_events_for_range,
};
use super::state::ScheduleState;
use super::types::{
    AvailabilityKind, DayTimeline, ScheduleAction, ScheduleAvailabilityBand, ScheduleDragMode,
    ScheduleEvent, ScheduleTone, ScheduleViewMode,
};
use super::view::TimeGridScheduleView;

fn d(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate { year, month, day }
}

#[test]
fn interval_graph_overlap_partitioning_expands_columns_and_keeps_touching_events_separate() {
    let day = d(2026, 6, 15);
    let raw = vec![
        // Cluster 1: A [9:00-12:00], B [9:00-10:00], C [10:00-11:00], D [9:30-10:30]
        // Expected: 3 columns. C can reuse col 1 after B ends at 10:00 and expand? No, D occupies col 2 [9:30-10:30].
        // E [11:00-12:00] overlaps only A (col 0), so E lands in col 1 and expands col_span = 2!
        RawTimedSegment {
            event_id: "a".into(),
            event_idx: 0,
            day,
            start_min: 540,
            end_min: 720,
            continues_before: false,
            continues_after: false,
        },
        RawTimedSegment {
            event_id: "b".into(),
            event_idx: 1,
            day,
            start_min: 540,
            end_min: 600,
            continues_before: false,
            continues_after: false,
        },
        RawTimedSegment {
            event_id: "d".into(),
            event_idx: 3,
            day,
            start_min: 570,
            end_min: 630,
            continues_before: false,
            continues_after: false,
        },
        RawTimedSegment {
            event_id: "c".into(),
            event_idx: 2,
            day,
            start_min: 600,
            end_min: 660,
            continues_before: false,
            continues_after: false,
        },
        RawTimedSegment {
            event_id: "e".into(),
            event_idx: 4,
            day,
            start_min: 660,
            end_min: 720,
            continues_before: false,
            continues_after: false,
        },
        // Cluster 2: Touching endpoint F [12:00-13:00] -> completely separate cluster with col_count = 1!
        RawTimedSegment {
            event_id: "f".into(),
            event_idx: 5,
            day,
            start_min: 720,
            end_min: 780,
            continues_before: false,
            continues_after: false,
        },
    ];

    let positioned = partition_day_overlaps(raw, DayTimeline::standard(day), 8, 18, 15);
    assert_eq!(positioned.len(), 6);

    let by_id = |id: &str| {
        positioned
            .iter()
            .find(|p| p.event_id == id)
            .expect("segment")
    };
    assert_eq!(by_id("a").col_count, 3);
    assert_eq!(by_id("a").col_index, 0);
    assert_eq!(by_id("b").col_index, 1);
    assert_eq!(by_id("d").col_index, 2);
    assert_eq!(
        by_id("c").col_index,
        1,
        "C reuses B's column cleanly at touching boundary 10:00"
    );
    assert_eq!(by_id("e").col_index, 1);
    assert_eq!(by_id("e").col_span, 2, "E expands across empty col 2");
    assert_eq!(
        by_id("f").col_count,
        1,
        "touching 12:00 boundary starts an independent cluster"
    );
    assert_eq!(by_id("f").col_span, 1);

    // Zero-duration event gets minimum visual duration and never produces zero height.
    let zero = partition_day_overlaps(
        vec![RawTimedSegment {
            event_id: "z".into(),
            event_idx: 0,
            day,
            start_min: 600,
            end_min: 600,
            continues_before: false,
            continues_after: false,
        }],
        DayTimeline::standard(day),
        8,
        18,
        15,
    );
    assert_eq!(zero.len(), 1);
    assert!(zero[0].height_pct > 0.0);
}

#[test]
fn overnight_split_multi_day_spanning_bars_and_dst_day_timelines() {
    let mon = d(2026, 3, 8); // Spring-forward DST day (23h = 1380 min)
    let tue = d(2026, 3, 9);
    let wed = d(2026, 3, 10);

    let events = vec![
        // Multi-day all-day spanning Mon..=Wed
        ScheduleEvent::all_day_span("conf", "Summit", mon, wed).tone(ScheduleTone::Accent),
        // Overnight timed event Mon 22:00 -> Tue 02:30 (4.5h < 24h -> split into 2 linked timed segments)
        ScheduleEvent {
            id: "deploy".into(),
            title: "Night Deploy".into(),
            subtitle: None,
            start_date: mon,
            start_min: 1320,
            end_date: tue,
            end_min: 150,
            all_day: false,
            tone: ScheduleTone::Warning,
            draggable: true,
            resizable: true,
        },
        // 4 overlapping single-day all-day bars on Mon to trigger +N more overflow (max lanes = 2)
        ScheduleEvent::all_day_span("a1", "Release 1", mon, mon),
        ScheduleEvent::all_day_span("a2", "Release 2", mon, mon),
    ];

    let timelines = vec![
        DayTimeline::spring_forward(mon, 120),
        DayTimeline::standard(tue),
        DayTimeline::fall_back(wed, 120),
    ];

    let split = split_events_for_range(&events, &timelines, 0, 24, 2);
    assert_eq!(split.all_day_bars.len(), 2, "only 2 visible spanning lanes");
    assert_eq!(split.all_day_bars[0].event_id, "conf");
    assert_eq!(split.all_day_bars[0].span_cols, 3);
    assert_eq!(split.all_day_overflows.len(), 1);
    assert_eq!(split.all_day_overflows[0].day, mon);
    assert_eq!(split.all_day_overflows[0].hidden_count, 1);

    // Overnight split produced continuation on Mon (clamped to 1380 min DST day) and Tue [0..150].
    assert_eq!(split.timed_by_day[0].len(), 1);
    assert!(split.timed_by_day[0][0].continues_after);
    assert_eq!(split.timed_by_day[0][0].end_min, 1380);
    assert_eq!(split.timed_by_day[1].len(), 1);
    assert!(split.timed_by_day[1][0].continues_before);
    assert_eq!(split.timed_by_day[1][0].start_min, 0);
    assert_eq!(split.timed_by_day[1][0].end_min, 150);

    // Month layout & Agenda grouping.
    let weeks = layout_month_weeks(2026, 3, &LocaleId::default(), &events, 2);
    assert_eq!(weeks.len(), 6);
    let agenda = layout_agenda(mon, 3, &events);
    assert_eq!(agenda.len(), 3);
}

#[test]
fn scroll_clipped_drag_move_resize_and_all_day_timed_conversion_plus_rtl_keys() {
    let mon = d(2026, 6, 15);
    let tue = d(2026, 6, 16);
    let mut state = ScheduleState::new(
        mon,
        vec![
            ScheduleEvent::timed("ev1", "Standup", mon, 540, 600),
            ScheduleEvent::all_day_span("ev2", "Offsite", mon, mon),
        ],
    );
    state.start_hour = 8;
    state.end_hour = 18;
    state.hour_height_px = 60.0;
    state.snap_minutes = 15;

    // 1. Scroll-clipped drag-to-move: viewport shows [120px..360px] (10:00..14:00).
    // Pointer at 900px (far below viewport) must clip to 360px (14:00)!
    assert!(state.begin_drag("ev1", ScheduleDragMode::Move, 0));
    state.update_drag(tue, 900.0, 120.0, 240.0, false);
    let act = state.commit_drag();
    match act {
        ScheduleAction::EventMoved(ev) => {
            assert_eq!(ev.start_date, tue);
            assert_eq!(ev.start_min, 840, "clipped to 14:00 (840m)");
            assert_eq!(ev.end_min, 900, "preserves 60m duration -> 15:00");
        }
        other => panic!("expected EventMoved, got {other:?}"),
    }

    // 2. Timed -> All-day conversion when dragged into all-day header zone.
    assert!(state.begin_drag("ev1", ScheduleDragMode::Move, 0));
    state.update_drag(tue, 10.0, 0.0, 300.0, true);
    assert!(matches!(state.commit_drag(), ScheduleAction::EventConverted(ev) if ev.all_day));

    // 3. All-day -> Timed conversion when dragged into timed grid.
    assert!(state.begin_drag("ev2", ScheduleDragMode::Move, 0));
    state.update_drag(tue, 120.0, 0.0, 600.0, false);
    match state.commit_drag() {
        ScheduleAction::EventConverted(ev) => {
            assert!(!ev.all_day);
            assert_eq!(ev.start_min, 600, "8:00 + 2h = 10:00");
            assert_eq!(ev.end_min, 660, "default 60m duration");
        }
        other => panic!("expected EventConverted, got {other:?}"),
    }

    // 4. ResizeEnd enforces minimum duration floor & Escape cancels drag.
    assert!(state.begin_drag("ev2", ScheduleDragMode::ResizeEnd, 0));
    let preview = compute_drag_preview(
        state.drag_session.as_ref().unwrap(),
        tue,
        0.0,
        0.0,
        600.0,
        60.0,
        8,
        18,
        15,
        false,
        60,
    );
    assert_eq!(preview.end_min, 615, "cannot resize below min 15m duration");
    assert_eq!(
        state.handle_key("Escape", false),
        ScheduleAction::DragCancelled
    );
    assert!(state.drag_session.is_none());

    // 5. RTL keyboard navigation reverses ArrowLeft / ArrowRight.
    state.set_mode(ScheduleViewMode::Day);
    let before = state.anchor_date;
    state.handle_key("ArrowLeft", true);
    assert_eq!(
        state.anchor_date,
        d(2026, 6, 16),
        "RTL ArrowLeft moves forward"
    );
    state.handle_key("ArrowRight", true);
    assert_eq!(state.anchor_date, before, "RTL ArrowRight moves backward");
}

#[test]
fn time_grid_schedule_view_mounts_all_modes_in_headless_surface() {
    let day = d(2026, 6, 15);
    let events = vec![
        ScheduleEvent::all_day_span("sprint", "Sprint Planning", day, d(2026, 6, 17)),
        ScheduleEvent::timed("sync", "Design Review", day, 600, 660),
    ];
    let avail = vec![ScheduleAvailabilityBand {
        day,
        start_min: 540,
        end_min: 720,
        kind: AvailabilityKind::Available,
        label: Some("Open".into()),
    }];

    for mode in [
        ScheduleViewMode::Week,
        ScheduleViewMode::Day,
        ScheduleViewMode::Month,
        ScheduleViewMode::Agenda,
    ] {
        let evs = events.clone();
        let av = avail.clone();
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            view! {
                TimeGridScheduleView(
                    test_id: "sched",
                    anchor_date: day,
                    events: evs.clone(),
                    availability: av.clone(),
                    mode: mode,
                )
            }
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("commit");
        assert!(surface.store().find_by_test_id("sched").is_some());
    }
}

#[test]
fn schedule_dispatched_slot_select_and_overnight_drag_preserve_duration() {
    use super::types::ScheduleTimeSlot;
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_TYPE_MOUSE, PointerEventInput,
        TimestampUs,
    };
    use std::sync::{Arc, Mutex};

    let day = d(2026, 6, 15);
    // Overnight move (22:00 -> 02:30 = 270 min) preserves full duration across midnight.
    let overnight = ScheduleEvent::timed_span("night", "Deploy", day, 22 * 60, d(2026, 6, 16), 150);
    let mut state = ScheduleState::new(day, vec![overnight]);
    assert!(state.begin_drag("night", ScheduleDragMode::Move, 0));
    state.update_drag(
        d(2026, 6, 16),
        14.0 * state.hour_height_px,
        0.0,
        2000.0,
        false,
    );
    let act = state.commit_drag();
    let ScheduleAction::EventMoved(moved) = act else {
        panic!("expected EventMoved, got {act:?}")
    };
    assert_eq!(moved.start_date, d(2026, 6, 16));
    assert_eq!(moved.end_date, d(2026, 6, 17));
    assert_eq!(moved.start_min, 21 * 60 - 15);
    assert_eq!(moved.end_min, 75);

    // Dispatched PointerDown -> commit -> PointerMove -> commit -> PointerUp selects a time slot.
    let picked: Arc<Mutex<Option<ScheduleTimeSlot>>> = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&picked);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sink = Arc::clone(&sink);
        view! {
            TimeGridScheduleView(
                test_id: "sched-dispatched",
                anchor_date: day,
                mode: ScheduleViewMode::Day,
                on_select_slot: move |slot: ScheduleTimeSlot| {
                    *sink.lock().expect("lock") = Some(slot);
                },
            )
        }
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let day_node = surface
        .store()
        .find_by_test_id("schedule-day-2026-06-15")
        .expect("day canvas");

    let mut down = EventBatchBuf::new();
    down.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: day_node,
        timestamp: TimestampUs(10),
        event: InteractionEvent::PointerDown,
        x: 50.0,
        y: 100.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.25)),
    });
    assert!(surface.dispatch_events(down.as_validated()));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit after down");

    let mut mv = EventBatchBuf::new();
    mv.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: day_node,
        timestamp: TimestampUs(20),
        event: InteractionEvent::PointerMove,
        x: 50.0,
        y: 200.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.50)),
    });
    assert!(surface.dispatch_events(mv.as_validated()));
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("commit after move");

    let mut up = EventBatchBuf::new();
    up.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: day_node,
        timestamp: TimestampUs(30),
        event: InteractionEvent::PointerUp,
        x: 50.0,
        y: 200.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.50)),
    });
    assert!(surface.dispatch_events(up.as_validated()));
    surface
        .commit_to(FrameId(4), &mut backend)
        .expect("commit after up");
    let slot = picked
        .lock()
        .expect("lock")
        .expect("dispatched slot selection");
    assert_eq!(slot.day, day);
    assert!(slot.end_min > slot.start_min);
}

#[test]
fn schedule_dispatched_resize_does_not_overwrite_with_move_and_ignores_second_pointer() {
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_TYPE_MOUSE, PointerEventInput,
        TimestampUs,
    };
    use std::sync::{Arc, Mutex};

    let day = d(2026, 6, 15);
    let moved_hit: Arc<Mutex<Option<ScheduleEvent>>> = Arc::new(Mutex::new(None));
    let resized_hit: Arc<Mutex<Option<ScheduleEvent>>> = Arc::new(Mutex::new(None));
    let mv_sink = Arc::clone(&moved_hit);
    let rs_sink = Arc::clone(&resized_hit);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mv_sink = Arc::clone(&mv_sink);
        let rs_sink = Arc::clone(&rs_sink);
        let evs = vec![ScheduleEvent::timed("e1", "Design", day, 9 * 60, 10 * 60)];
        view! {
            TimeGridScheduleView(
                test_id: "sched-resize",
                anchor_date: day,
                mode: ScheduleViewMode::Day,
                events: evs,
                on_move_event: move |ev: ScheduleEvent| { *mv_sink.lock().expect("lock") = Some(ev); },
                on_resize_event: move |ev: ScheduleEvent| { *rs_sink.lock().expect("lock") = Some(ev); },
            )
        }
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let handle_node = surface
        .store()
        .find_by_test_id("schedule-resize-end-e1")
        .expect("resize handle");
    let day_node = surface
        .store()
        .find_by_test_id("schedule-day-2026-06-15")
        .expect("day canvas");

    let mut down = EventBatchBuf::new();
    down.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: handle_node,
        timestamp: TimestampUs(10),
        event: InteractionEvent::PointerDown,
        x: 50.0,
        y: 120.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.2)),
    });
    // Secondary pointer down mid-drag must be ignored.
    down.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: day_node,
        timestamp: TimestampUs(12),
        event: InteractionEvent::PointerDown,
        x: 50.0,
        y: 300.0,
        pointer_id: 2,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: false,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.8)),
    });
    assert!(surface.dispatch_events(down.as_validated()));
    surface.commit_to(FrameId(2), &mut backend).expect("commit");

    let mut mv = EventBatchBuf::new();
    mv.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: day_node,
        timestamp: TimestampUs(20),
        event: InteractionEvent::PointerMove,
        x: 50.0,
        y: 260.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.5)),
    });
    assert!(surface.dispatch_events(mv.as_validated()));
    surface.commit_to(FrameId(3), &mut backend).expect("commit");

    let mut up = EventBatchBuf::new();
    up.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: day_node,
        timestamp: TimestampUs(30),
        event: InteractionEvent::PointerUp,
        x: 50.0,
        y: 260.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.5)),
    });
    assert!(surface.dispatch_events(up.as_validated()));
    surface.commit_to(FrameId(4), &mut backend).expect("commit");

    assert!(
        moved_hit.lock().expect("lock").is_none(),
        "resize handle must not degrade into move"
    );
    let resized = resized_hit
        .lock()
        .expect("lock")
        .clone()
        .expect("on_resize_event fired");
    assert_eq!(resized.start_min, 9 * 60);
    assert!(resized.end_min > 10 * 60);
}

#[test]
fn schedule_scrolled_all_day_timed_conversion_round_trip() {
    let day = d(2026, 6, 15);
    let mut state = ScheduleState::new(
        day,
        vec![ScheduleEvent::all_day_span("a1", "Conf", day, day)],
    );
    assert!(state.begin_drag("a1", ScheduleDragMode::Move, 0));
    // Drop into scrolled timed grid (`scroll_top = 2 hours`, `pointer_y = 3 hours`).
    let hh = state.hour_height_px;
    state.update_drag(day, 3.0 * hh, 2.0 * hh, 6.0 * hh, false);
    let ScheduleAction::EventConverted(timed) = state.commit_drag() else {
        panic!("expected conversion to timed")
    };
    assert!(!timed.all_day);
    assert_eq!(timed.start_min, (u16::from(state.start_hour) + 3) * 60);

    // Drag back above grid into all-day strip.
    assert!(state.begin_drag("a1", ScheduleDragMode::Move, 0));
    state.update_drag(day, 0.0, 2.0 * hh, 6.0 * hh, true);
    let ScheduleAction::EventConverted(back) = state.commit_drag() else {
        panic!("expected conversion back to all-day")
    };
    assert!(back.all_day);
}

#[test]
fn schedule_multiday_grab_offset_and_overnight_continuation_handles() {
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, LayoutEventInput, NV_POINTER_TYPE_MOUSE,
        PointerEventInput, TimestampUs,
    };
    use nativeview_tables::test_id::visit_by_test_id;
    use std::ops::ControlFlow;
    use std::sync::{Arc, Mutex};

    // 1. Multi-day all-day drag from day 3 (offset 2) does not jump when pointer stays on day 3.
    let mon = d(2026, 6, 15);
    let wed = d(2026, 6, 17);
    let thu = d(2026, 6, 18);
    let mut span_state = ScheduleState::new(
        mon,
        vec![ScheduleEvent::all_day_span("span", "Offsite", mon, wed)],
    );
    assert!(span_state.begin_drag_with_day_offset("span", ScheduleDragMode::Move, 0, 2));
    span_state.update_drag(wed, 0.0, 0.0, 500.0, true);
    assert_eq!(
        span_state.commit_drag(),
        ScheduleAction::None,
        "staying on grabbed day must not jump"
    );

    assert!(span_state.begin_drag_with_day_offset("span", ScheduleDragMode::Move, 0, 2));
    span_state.update_drag(thu, 0.0, 0.0, 500.0, true);
    let ScheduleAction::EventMoved(shifted) = span_state.commit_drag() else {
        panic!("expected shifted multi-day span");
    };
    assert_eq!(shifted.start_date, d(2026, 6, 16));
    assert_eq!(shifted.end_date, thu);

    // 1b. Timed >= 24h multi-day event dragged in all-day strip preserves timed span & duration.
    let mut long_timed = ScheduleState::new(
        mon,
        vec![ScheduleEvent::timed_span(
            "lt",
            "Hackathon",
            mon,
            9 * 60,
            wed,
            17 * 60,
        )],
    );
    assert!(long_timed.begin_drag("lt", ScheduleDragMode::Move, 0));
    long_timed.update_drag(d(2026, 6, 16), 0.0, 0.0, 500.0, true);
    let ScheduleAction::EventMoved(lt_moved) = long_timed.commit_drag() else {
        panic!("timed >= 24h spanning event must stay timed, not convert to 1-day all-day");
    };
    assert!(!lt_moved.all_day);
    assert_eq!(lt_moved.start_date, d(2026, 6, 16));
    assert_eq!(lt_moved.end_date, thu);
    assert_eq!(lt_moved.start_min, 9 * 60);
    assert_eq!(lt_moved.end_min, 17 * 60);

    // 1c. Resizing a midnight-ending overnight event (`Mon 19:00 -> Tue 00:00`) to `Mon 20:00`
    // resolves `end_date` back to `Mon` (1h duration, NOT 25h `Mon 19:00 -> Tue 20:00`).
    let tue = d(2026, 6, 16);
    let mut mid_state = ScheduleState::new(
        mon,
        vec![ScheduleEvent::timed_span(
            "mid",
            "MidnightEnd",
            mon,
            19 * 60,
            tue,
            0,
        )],
    );
    assert!(mid_state.begin_drag("mid", ScheduleDragMode::ResizeEnd, 0));
    let hh = mid_state.hour_height_px;
    // Grid starts at 07:00 -> 20:00 is 13 hours down.
    mid_state.update_drag(mon, 13.0 * hh, 0.0, 2000.0, false);
    let ScheduleAction::EventResized(mid_resized) = mid_state.commit_drag() else {
        panic!("expected EventResized for midnight-ending overnight event");
    };
    assert_eq!(mid_resized.start_date, mon);
    assert_eq!(mid_resized.end_date, mon);
    assert_eq!(mid_resized.start_min, 19 * 60);
    assert_eq!(mid_resized.end_min, 20 * 60);

    // 2. Rendered overnight continuation (Mon 20:00 -> Tue 09:00 on 07:00..21:00 grid) uses
    // visible clipped interval [07:00, 09:00] so grabbing midpoint (`norm_y = 0.5` = 08:00) and
    // moving 1 hour down to 09:00 shifts cleanly to Mon 21:00 -> Tue 10:00.
    let moved_out: Arc<Mutex<Option<ScheduleEvent>>> = Arc::new(Mutex::new(None));
    let mv_sink = Arc::clone(&moved_out);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mv_sink = Arc::clone(&mv_sink);
        let evs = vec![
            ScheduleEvent::timed_span("ov1", "Release", mon, 20 * 60, tue, 9 * 60),
            ScheduleEvent::timed_span("mid", "MidnightEnd", mon, 19 * 60, tue, 0),
        ];
        view! {
            TimeGridScheduleView(
                test_id: "sched-ov-handles",
                anchor_date: mon,
                mode: ScheduleViewMode::Week,
                events: evs,
                on_move_event: move |ev: ScheduleEvent| { *mv_sink.lock().expect("lock") = Some(ev); },
            )
        }
    });
    let mut backend = HeadlessBackend::new();
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit overnight");

    let mut start_handles = 0usize;
    let mut end_handles = 0usize;
    let mut mid_end_handles = 0usize;
    let mut ov_cards = Vec::new();
    let mut stack = Vec::new();
    visit_by_test_id(
        surface.store(),
        "schedule-resize-start-ov1",
        &mut stack,
        |_| {
            start_handles += 1;
            ControlFlow::Continue(())
        },
    );
    visit_by_test_id(
        surface.store(),
        "schedule-resize-end-ov1",
        &mut stack,
        |_| {
            end_handles += 1;
            ControlFlow::Continue(())
        },
    );
    visit_by_test_id(
        surface.store(),
        "schedule-resize-end-mid",
        &mut stack,
        |_| {
            mid_end_handles += 1;
            ControlFlow::Continue(())
        },
    );
    visit_by_test_id(surface.store(), "schedule-event-ov1", &mut stack, |id| {
        ov_cards.push(id);
        ControlFlow::Continue(())
    });
    assert_eq!(
        start_handles, 1,
        "start resize handle must render only on opening fragment"
    );
    assert_eq!(
        end_handles, 1,
        "end resize handle must render only on closing fragment"
    );
    assert_eq!(
        mid_end_handles, 1,
        "midnight-ending overnight event must emit end resize handle on opening fragment"
    );
    assert_eq!(
        ov_cards.len(),
        2,
        "overnight event should render opening + continuation cards"
    );

    // Derive Tuesday's X coordinate from `visible_timelines()` so locale weekday ordering is exact.
    let tls = ScheduleState::new(mon, Vec::new()).visible_timelines();
    let tue_col = tls
        .iter()
        .position(|t| t.date == tue)
        .expect("tuesday column");
    let tue_x = ((tue_col as f32 + 0.5) / tls.len() as f32) * 700.0;

    let days_surface = surface
        .store()
        .find_by_test_id("schedule-days-surface")
        .expect("days surface");
    let mut lay = EventBatchBuf::new();
    lay.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: days_surface,
        timestamp: TimestampUs(1),
        x: 0.0,
        y: 0.0,
        width: 700.0,
        height: 14.0 * 56.0,
    });
    assert!(surface.dispatch_events(lay.as_validated()));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit layout");

    // Grab Tue card at midpoint (`norm_y = 0.5` -> 08:00 on clipped [07:00, 09:00]) and move 1h down.
    let mut move_ev = EventBatchBuf::new();
    move_ev.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: ov_cards[1],
        timestamp: TimestampUs(10),
        event: InteractionEvent::PointerDown,
        x: tue_x,
        y: 56.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.5)),
    });
    move_ev.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: days_surface,
        timestamp: TimestampUs(20),
        event: InteractionEvent::PointerMove,
        x: tue_x,
        y: 112.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    assert!(surface.dispatch_events(move_ev.as_validated()));
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("commit during overnight drag");
    assert!(
        surface
            .store()
            .find_by_test_id("schedule-drag-preview")
            .is_some(),
        "overnight continuation preview must render on Tuesday while Mon 21:00 is at grid bottom"
    );

    let mut up_ev = EventBatchBuf::new();
    up_ev.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: days_surface,
        timestamp: TimestampUs(30),
        event: InteractionEvent::PointerUp,
        x: tue_x,
        y: 112.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    assert!(surface.dispatch_events(up_ev.as_validated()));
    surface
        .commit_to(FrameId(4), &mut backend)
        .expect("commit after drag");
    let shifted_ov = moved_out
        .lock()
        .expect("lock")
        .clone()
        .expect("continuation drag committed");
    assert_eq!(shifted_ov.start_date, mon);
    assert_eq!(shifted_ov.start_min, 21 * 60);
    assert_eq!(shifted_ov.end_date, tue);
    assert_eq!(shifted_ov.end_min, 10 * 60);
}

#[test]
fn schedule_p1_regressions_shortcuts_nondrag_rtl_midnight_and_custom_render() {
    use crate::components::schedule::layout::{effective_event_end_date, layout_agenda};
    use crate::components::schedule::{ScheduleEventRenderContext, TimeGridScheduleView};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NV_POINTER_TYPE_MOUSE,
        PointerEventInput, SurfaceId, TimestampUs,
    };
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_tables::LayoutDirection;
    use nativeview_view::{AnyView, ReactiveSurface, view};
    use std::sync::{Arc, Mutex};

    let mon = d(2026, 6, 15);
    let tue = d(2026, 6, 16);
    let mid_ev = ScheduleEvent::timed_span("mid0", "MidnightEnd", mon, 21 * 60, tue, 0);
    assert_eq!(
        effective_event_end_date(&mid_ev),
        mon,
        "midnight-ending event must not leak onto Tue"
    );
    let agenda = layout_agenda(mon, 2, std::slice::from_ref(&mid_ev));
    assert_eq!((agenda.len(), agenda[0].day), (1, mon));
    // Overnight move starting at 01:00 must not jump forward to win_start (07:00), and Escape clears slot drag.
    let mut ov_st = ScheduleState::new(
        mon,
        vec![ScheduleEvent::timed_span(
            "ov",
            "Night",
            mon,
            23 * 60,
            tue,
            120,
        )],
    );
    assert!(ov_st.begin_drag("ov", ScheduleDragMode::Move, 420));
    ov_st.update_drag(tue, 60.0, 0.0, 2000.0, false);
    assert!(ov_st.drag_session.as_ref().expect("sess").preview_start_min < 7 * 60);
    ov_st.begin_slot_select(mon, 9 * 60);
    assert_eq!(
        ov_st.handle_key("Escape", false),
        ScheduleAction::DragCancelled
    );
    assert!(ov_st.drag_session.is_none() && ov_st.slot_drag_anchor.is_none());

    let slot_fired = Arc::new(Mutex::new(false));
    let slot_sink = Arc::clone(&slot_fired);
    let mode_out = Arc::new(Mutex::new(ScheduleViewMode::Week));
    let mode_sink = Arc::clone(&mode_out);
    let fixed_ev =
        ScheduleEvent::timed("locked", "Locked", mon, 9 * 60, 10 * 60).editable(false, false);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (slot_sink, mode_sink) = (Arc::clone(&slot_sink), Arc::clone(&mode_sink));
        view! {
            TimeGridScheduleView(
                test_id: "sched-p1", anchor_date: mon,
                events: vec![fixed_ev.clone(), ScheduleEvent::all_day_span("ad1", "AllDay", mon, tue)],
                mode: ScheduleViewMode::Week, direction: LayoutDirection::Rtl,
                on_select_slot: move |_| { *slot_sink.lock().expect("lock") = true; },
                on_mode_change: move |m| { *mode_sink.lock().expect("lock") = m; },
                render_event: move |ctx: ScheduleEventRenderContext| {
                    AnyView::new(view! { Text(test_id: format!("custom-{}", ctx.event.id), ctx.event.title) })
                },
            )
        }
    });
    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    assert!(
        surface.store().find_by_test_id("custom-ad1").is_some(),
        "render_event must run in all-day strip"
    );
    let root = surface.store().find_by_test_id("sched-p1").expect("root");
    let card = surface
        .store()
        .find_by_test_id("schedule-event-locked")
        .expect("locked card");
    let mut evs = EventBatchBuf::new();
    evs.push_key(
        InteractionEvent::KeyDown,
        KeyEventInput {
            surface: SurfaceId::ROOT,
            node: root,
            timestamp: TimestampUs(1),
            key: "m",
            code: "KeyM",
            flags: EventFlags::MOD_META,
            key_code: 0,
        },
    );
    evs.push_pointer(PointerEventInput {
        surface: SurfaceId::ROOT,
        node: card,
        timestamp: TimestampUs(2),
        event: InteractionEvent::PointerDown,
        x: 50.0,
        y: 120.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.5)),
    });
    assert!(surface.dispatch_events(evs.as_validated()));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit 2");
    assert_eq!(
        *mode_out.lock().expect("lock"),
        ScheduleViewMode::Week,
        "Cmd+M must not hijack OS shortcut"
    );
    assert!(
        !*slot_fired.lock().expect("lock"),
        "non-draggable card click must not trigger slot selection"
    );
}
