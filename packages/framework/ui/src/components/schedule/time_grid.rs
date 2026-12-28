//! Week and Day vertical time-grid subview for [`crate::components::schedule::TimeGridScheduleView`].

use nativeview_abi::{FlexDirection, FlexJustify, InteractionEvent};
use nativeview_i18n::{NameWidth, weekday_name};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Overflow};
use nativeview_view::{AnyView, AriaProps, Node, Text, View};

use crate::components::schedule::all_day::render_all_day_strip;
use crate::components::schedule::layout::{split_events_for_range, timeline_window_bounds};
use crate::components::schedule::state::{ScheduleHandle, ScheduleState};
use crate::components::schedule::time_grid_column::{DayColumnSpec, render_day_column};
use crate::components::schedule::types::{
    DayTimeline, ScheduleAction, ScheduleEvent, ScheduleTimeSlot,
};
use crate::components::schedule::view::ScheduleEventRenderContext;
use crate::theme::use_theme;

fn gutter_hour_labels(timelines: &[DayTimeline], start_hour: u8, end_hour: u8) -> Vec<String> {
    let primary = timelines.first().copied();
    let (_, max_end) = timelines
        .iter()
        .map(|&tl| timeline_window_bounds(tl, start_hour, end_hour))
        .fold(
            (u16::from(start_hour) * 60, u16::from(end_hour) * 60),
            |(s0, e0), (s, e)| (s0.min(s), e0.max(e)),
        );
    let total_slots =
        usize::from(((max_end.saturating_sub(u16::from(start_hour) * 60)) / 60).max(1));
    let skip_h = (timelines.len() == 1)
        .then(|| {
            primary
                .and_then(|t| t.skipped_hour_start)
                .map(|m| (m / 60) as u8)
        })
        .flatten();
    let rep_h = (timelines.len() == 1)
        .then(|| {
            primary
                .and_then(|t| t.repeated_hour_start)
                .map(|m| (m / 60) as u8)
        })
        .flatten();
    let mut out = Vec::with_capacity(total_slots);
    let mut h = start_hour;
    while out.len() < total_slots && h < 24 {
        if skip_h == Some(h) {
            h += 1;
            continue;
        }
        out.push(format!("{h:02}:00"));
        if rep_h == Some(h) && out.len() < total_slots {
            out.push(format!("{h:02}:00*"));
        }
        h += 1;
    }
    while out.len() < total_slots {
        out.push(format!("{:02}:00", (start_hour as usize + out.len()) % 24));
    }
    out
}

/// Renders the Week or Day vertical time grid with all-day spanning strip, availability bands,
/// side-by-side partitioned events, time-slot selection, and drag/resize triggers.
#[allow(clippy::too_many_arguments)]
pub fn render_time_grid_view(
    sched: ScheduleHandle,
    is_rtl: bool,
    capture_target: LocalSignal<Option<(u32, NodeId)>>,
    on_select_event: Option<Callback<ScheduleEvent>>,
    on_move_event: Option<Callback<ScheduleEvent>>,
    on_resize_event: Option<Callback<ScheduleEvent>>,
    on_select_slot: Option<Callback<ScheduleTimeSlot>>,
    render_event: Option<Callback<ScheduleEventRenderContext, AnyView>>,
) -> impl View {
    let snapshot = sched.with_state(|s| {
        let tls = s.visible_timelines();
        let split = split_events_for_range(
            &s.events,
            &tls,
            s.start_hour,
            s.end_hour,
            s.max_visible_lanes,
        );
        (
            tls,
            split,
            s.events.clone(),
            s.availability.clone(),
            s.start_hour,
            s.end_hour,
            s.hour_height_px,
            s.selected_event_id.clone(),
            s.locale.clone(),
        )
    });
    let (
        timelines,
        split,
        events,
        availability,
        start_hour,
        end_hour,
        hour_h,
        selected_id,
        locale,
    ) = snapshot;
    let gutter_labels = gutter_hour_labels(&timelines, start_hour, end_hour);
    let total_hours = gutter_labels.len().max(1);
    let grid_height = total_hours as f32 * hour_h;
    let grid_span_min = (total_hours as f32) * 60.0;

    let all_day_body_rect: LocalSignal<(f32, f32, f32, f32)> =
        LocalSignal::new((0.0, 0.0, 0.0, 0.0));
    let days_body_rect: LocalSignal<(f32, f32, f32, f32)> =
        LocalSignal::new((0.0, 0.0, 0.0, grid_height));
    let scroll_top: LocalSignal<f32> = LocalSignal::new(0.0);
    let viewport_h: LocalSignal<f32> = LocalSignal::new(grid_height);
    let visible_days: Vec<nativeview_i18n::CalendarDate> =
        timelines.iter().map(|t| t.date).collect();
    let all_day_strip = render_all_day_strip(
        sched,
        is_rtl,
        &split.all_day_bars,
        &split.all_day_overflows,
        &events,
        &visible_days,
        selected_id.as_deref(),
        grid_height,
        capture_target,
        all_day_body_rect,
        days_body_rect,
        scroll_top,
        viewport_h,
        on_select_event,
        on_move_event,
        on_resize_event,
        render_event,
    );

    let mut gutter = Node::new()
        .data_slot("schedule-hour-gutter")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .min_width_px(t.scaled_control_px(52.0))
                .flex_shrink(0.0)
        });
    for lbl in gutter_labels {
        gutter = gutter.child(
            Node::new()
                .style(move || {
                    TypedStyle::new()
                        .min_height_px(hour_h)
                        .justify_content(FlexJustify::FlexStart)
                })
                .child(Text(lbl).style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.tertiary)
                        .font_size(t.typography.caption.size)
                        .line_height_ratio(t.typography.caption.line_height)
                })),
        );
    }

    let mut headers_inner = Node::new().style(move || {
        let t = use_theme();
        TypedStyle::new()
            .flex_direction(if is_rtl {
                FlexDirection::RowReverse
            } else {
                FlexDirection::Row
            })
            .flex_grow(1.0)
            .min_width_px(0.0)
            .gap(t.spacing.xs)
    });
    let headers_row_gutter = Node::new().style(move || {
        let t = use_theme();
        TypedStyle::new()
            .min_width_px(t.scaled_control_px(52.0))
            .flex_shrink(0.0)
    });
    let mut cols_row = Node::new()
        .data_slot("schedule-grid-body")
        .aria(AriaProps::new().role(AriaRole::Grid).label("Time grid"))
        .on_layout(move |cx| {
            if cx.event().height() > 1.0 {
                let _ = viewport_h.try_set(cx.event().height());
            }
        })
        .on_scroll(move |cx| {
            let _ = scroll_top.try_set(cx.event().y().max(0.0));
        })
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .overflow_y(Overflow::Auto)
                .gap(t.spacing.xs)
                .width_pct(100.0)
        })
        .child(gutter);

    let tls_for_drag = timelines.clone();

    // Stable pointer-capture owner wrapping all day columns (handles cross-day drag/resize/slot gestures).
    let mut days_columns_surface = Node::new()
        .test_id("schedule-days-surface")
        .data_slot("schedule-days-surface")
        .on_layout(move |cx| {
            let ev = cx.event();
            if ev.width() > 1.0 && ev.height() > 1.0 {
                let _ = days_body_rect.try_set((ev.x(), ev.y(), ev.width(), ev.height()));
            }
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if cx.event().pointer_button() != 0 || capture_target.peek().is_some() {
                return;
            }
            let _ = capture_target.try_set(Some((cx.event().pointer_id(), cx.current_target())));
            let _ = cx.set_pointer_capture(cx.current_target());
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            if capture_target.peek().map(|(pid, _)| pid) != Some(cx.event().pointer_id())
                || tls_for_drag.is_empty()
            {
                return;
            }
            if sched.with_state(|s| s.drag_session.is_none() && s.slot_drag_anchor.is_none()) {
                let _ = capture_target.try_set(None);
                let _ = cx.release_pointer_capture(cx.current_target());
                return;
            }
            let (bx, by, bw, bh) = days_body_rect.peek();
            let (_, ay, aw, ah) = all_day_body_rect.peek();
            let st = scroll_top.peek();
            let vh = viewport_h.peek();
            let has_layout = bw > 1.0 && bh > 1.0;
            let eff_h = if bh > 1.0 { bh } else { grid_height };
            let nx = cx.event().target_norm_x().unwrap_or_else(|| {
                if bw > 1.0 {
                    (cx.event().x() - bx) / bw
                } else {
                    0.0
                }
            });
            let ny = cx
                .event()
                .target_norm_y()
                .unwrap_or_else(|| (cx.event().y() - by + st) / eff_h);
            let raw_idx = ((nx.clamp(0.0, 0.9999)) * tls_for_drag.len() as f32).floor() as usize;
            let clamped_idx = raw_idx.min(tls_for_drag.len() - 1);
            let col_idx = if is_rtl {
                tls_for_drag.len() - 1 - clamped_idx
            } else {
                clamped_idx
            };
            let target_tl = tls_for_drag[col_idx];
            let target_day = target_tl.date;
            let (tl_start, tl_end) = timeline_window_bounds(target_tl, start_hour, end_hour);
            let above_grid = if has_layout {
                if aw > 1.0 && ah > 1.0 {
                    cx.event().y() <= ay + ah
                } else {
                    cx.event().y() < by
                }
            } else {
                ny < 0.0
            };
            let py = if has_layout {
                (cx.event().y() - by + st).clamp(0.0, grid_height)
            } else {
                ny.clamp(0.0, 1.0) * grid_height
            };
            let raw_m = tl_start
                .saturating_add(((py / grid_height.max(1.0)).clamp(0.0, 1.0) * grid_span_min).round() as u16);
            let m = raw_m.clamp(tl_start, tl_end);
            sched.update(|s| {
                if s.drag_session.is_some() {
                    s.update_drag(target_day, py, st, vh, above_grid);
                } else if s.slot_drag_anchor.is_some() {
                    s.update_slot_select(m);
                }
            });
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            if capture_target.peek().map(|(pid, _)| pid) != Some(cx.event().pointer_id()) {
                return;
            }
            let _ = capture_target.try_set(None);
            let _ = cx.release_pointer_capture(cx.current_target());
            let drag_act = sched.update(ScheduleState::commit_drag);
            match drag_act {
                ScheduleAction::EventMoved(ev) | ScheduleAction::EventConverted(ev) => {
                    if let Some(cb) = on_move_event {
                        let _ = cb.try_call(ev);
                    }
                    return;
                }
                ScheduleAction::EventResized(ev) => {
                    if let Some(cb) = on_resize_event {
                        let _ = cb.try_call(ev);
                    }
                    return;
                }
                _ => {}
            }
            let slot_act = sched.update(ScheduleState::commit_slot_select);
            if let ScheduleAction::SlotSelected(slot) = slot_act
                && let Some(cb) = on_select_slot
            {
                let _ = cb.try_call(slot);
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |cx| {
            if capture_target.peek().map(|(pid, _)| pid) != Some(cx.event().pointer_id()) {
                return;
            }
            let _ = capture_target.try_set(None);
            let _ = cx.release_pointer_capture(cx.current_target());
            sched.update(|s| {
                s.cancel_drag();
                s.slot_drag_anchor = None;
            });
        })
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(if is_rtl {
                    FlexDirection::RowReverse
                } else {
                    FlexDirection::Row
                })
                .flex_grow(1.0)
                .min_width_px(0.0)
                .gap(t.spacing.xs)
        });

    for (di, tl) in timelines.iter().enumerate() {
        let day = tl.date;
        let wd = weekday_name(&locale, day.weekday(), NameWidth::Abbreviated);
        let col_header = format!("{} {:02}/{:02}", wd, day.month, day.day);
        headers_inner = headers_inner.child(
            Node::new()
                .style(move || TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                .child(Text(col_header.clone()).style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                        .line_height_ratio(t.typography.caption.line_height)
                        .font_weight(600)
                })),
        );

        let segs = split.timed_by_day.get(di).map(Vec::as_slice).unwrap_or(&[]);
        days_columns_surface = days_columns_surface.child(render_day_column(
            sched,
            DayColumnSpec {
                timeline: *tl,
                col_header,
                start_hour,
                end_hour,
                grid_height,
                grid_span_min,
                is_rtl,
                events: &events,
                availability: &availability,
                segments: segs,
                selected_id: selected_id.as_deref(),
                capture_target,
                on_select_event,
                render_event,
            },
        ));
    }

    let headers_row = Node::new()
        .data_slot("schedule-day-headers")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .gap(t.spacing.xs)
                .width_pct(100.0)
        })
        .child(headers_row_gutter)
        .child(headers_inner);
    cols_row = cols_row.child(days_columns_surface);

    Node::new()
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.xs)
                .width_pct(100.0)
        })
        .child(all_day_strip)
        .child(headers_row)
        .child(cols_row)
}
