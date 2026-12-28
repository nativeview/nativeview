//! Per-day column, availability band, drag preview, and event card rendering for [`super::time_grid`].

use nativeview_abi::{Dimension, InteractionEvent};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Position};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, Show, Text};

use crate::components::interactive::InteractionProps;
use crate::components::schedule::layout::{PositionedEventSegment, timeline_window_bounds};
use crate::components::schedule::state::{ScheduleHandle, ScheduleState};
use crate::components::schedule::types::{
    DayTimeline, ScheduleAvailabilityBand, ScheduleDragMode, ScheduleEvent,
};
use crate::components::schedule::view::ScheduleEventRenderContext;
use crate::components::schedule::views_extra::format_iso_date;
use crate::theme::use_theme;

/// Shared per-column layout parameters for [`render_day_column`].
pub(crate) struct DayColumnSpec<'a> {
    pub timeline: DayTimeline,
    pub col_header: String,
    pub start_hour: u8,
    pub end_hour: u8,
    pub grid_height: f32,
    pub grid_span_min: f32,
    pub is_rtl: bool,
    pub events: &'a [ScheduleEvent],
    pub availability: &'a [ScheduleAvailabilityBand],
    pub segments: &'a [PositionedEventSegment],
    pub selected_id: Option<&'a str>,
    pub capture_target: LocalSignal<Option<(u32, NodeId)>>,
    pub on_select_event: Option<Callback<ScheduleEvent>>,
    pub render_event: Option<Callback<ScheduleEventRenderContext, AnyView>>,
}

/// Renders one vertical day column scaled against the shared `grid_span_min` (1:1 with `hour_h`
/// per 60 minutes) while clamping intervals to `timeline`'s own `[win_start, win_end]`.
pub(crate) fn render_day_column(sched: ScheduleHandle, spec: DayColumnSpec<'_>) -> Node {
    let tl = spec.timeline;
    let day = tl.date;
    let (win_start_min, win_end_min) = timeline_window_bounds(tl, spec.start_hour, spec.end_hour);
    let grid_span = spec.grid_span_min.max(60.0);
    let day_span = f32::from(win_end_min.saturating_sub(win_start_min)).max(1.0);
    let max_day_pct = ((day_span / grid_span) * 100.0).min(100.0);
    let day_cap = tl.day_minutes.max(60);
    let grid_height = spec.grid_height;
    let capture_target = spec.capture_target;

    let mut day_canvas = Node::new()
        .test_id(format!("schedule-day-{}", format_iso_date(day)))
        .aria(AriaProps::new().role(AriaRole::GridCell).label(spec.col_header))
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .position(Position::Relative)
                .flex_grow(1.0)
                .min_width_px(0.0)
                .min_height_px(grid_height)
                .bg(t.surface.base)
                .border(1.0, t.border.subtle)
                .radius(t.radius.sm)
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if cx.event().pointer_button() != 0
                || capture_target.peek().is_some()
                || sched.with_state(|s| s.drag_session.is_some())
            {
                return;
            }
            if let Some(ny) = cx.event().target_norm_y() {
                let raw_m = win_start_min
                    .saturating_add((ny.clamp(0.0, 1.0) * grid_span).round() as u16);
                let m = raw_m.clamp(win_start_min, win_end_min);
                sched.update(|s| s.begin_slot_select(day, m));
            }
        });

    for band in spec.availability.iter().filter(|b| b.day == day) {
        let bs = band.start_min.clamp(win_start_min, win_end_min);
        let be = band.end_min.clamp(bs, win_end_min);
        if be <= bs {
            continue;
        }
        let top_pct = (f32::from(bs - win_start_min) / grid_span) * 100.0;
        let h_pct = ((f32::from(be - bs) / grid_span) * 100.0).min((max_day_pct - top_pct).max(0.0));
        let kind = band.kind;
        day_canvas = day_canvas.child(Node::new().data_slot("schedule-availability-band").style(
            move || {
                let t = use_theme();
                let (bg, border) = kind.colors(&t);
                TypedStyle::new()
                    .position(Position::Absolute)
                    .inset_top(Dimension::Percent(top_pct))
                    .height_pct(h_pct)
                    .inset_left(Dimension::Percent(0.0))
                    .width_pct(100.0)
                    .bg(bg)
                    .border(1.0, border)
            },
        ));
    }

    // Reactive selected time-slot highlight (updates smoothly without remounting grid).
    day_canvas = day_canvas.child(Show::new(
        move || {
            sched.with_state(|s| {
                s.selected_slot
                    .is_some_and(|sl| sl.day == day && sl.end_min > sl.start_min)
            })
        },
        move || {
            Node::new()
                .test_id("schedule-selected-slot")
                .style(move || {
                    let t = use_theme();
                    let (top_pct, h_pct) = sched.with_state(|s| {
                        s.selected_slot
                            .filter(|sl| sl.day == day && sl.end_min > sl.start_min)
                            .map_or((0.0, 0.0), |sl| {
                                let cl_s = sl.start_min.clamp(win_start_min, win_end_min);
                                let cl_e = sl.end_min.clamp(cl_s, win_end_min);
                                let tp = (f32::from(cl_s - win_start_min) / grid_span) * 100.0;
                                let hp = ((f32::from(cl_e - cl_s) / grid_span) * 100.0)
                                    .min((max_day_pct - tp).max(0.5));
                                (tp, hp)
                            })
                    });
                    TypedStyle::new()
                        .position(Position::Absolute)
                        .inset_top(Dimension::Percent(top_pct))
                        .height_pct(h_pct)
                        .inset_left(Dimension::Percent(0.0))
                        .width_pct(100.0)
                        .bg(t.status.accent.subtle)
                        .border(1.0, crate::components::roles::accent_indicator(&t))
                })
        },
    ));

    // Live visible drag-preview overlay on every day intersected by the dragged interval.
    let preview_bounds_for_day = move |s: &ScheduleState| -> Option<(f32, f32)> {
        let d = s.drag_session.as_ref()?;
        if d.preview_all_day || day < d.preview_start_date || day > d.preview_end_date {
            return None;
        }
        if day == d.preview_end_date
            && d.preview_end_date > d.preview_start_date
            && d.preview_end_min == 0
        {
            return None;
        }
        let seg_s = if day == d.preview_start_date {
            d.preview_start_min
        } else {
            0
        };
        let seg_e = if day == d.preview_end_date {
            d.preview_end_min
        } else {
            day_cap
        };
        let vis_s = seg_s.clamp(win_start_min, win_end_min);
        let vis_e = seg_e.clamp(vis_s, win_end_min);
        if vis_e <= vis_s {
            return None;
        }
        let raw_top = (f32::from(vis_s - win_start_min) / grid_span) * 100.0;
        let h_pct = ((f32::from(vis_e - vis_s) / grid_span) * 100.0)
            .max(2.0)
            .min(max_day_pct);
        let top_pct = raw_top.min((max_day_pct - h_pct).max(0.0));
        Some((top_pct, h_pct))
    };
    day_canvas = day_canvas.child(Show::new(
        move || sched.with_state(|s| preview_bounds_for_day(s).is_some()),
        move || {
            Node::new().test_id("schedule-drag-preview").style(move || {
                let t = use_theme();
                let (top_pct, h_pct) =
                    sched.with_state(|s| preview_bounds_for_day(s).unwrap_or((0.0, 0.0)));
                TypedStyle::new()
                    .position(Position::Absolute)
                    .inset_top(Dimension::Percent(top_pct))
                    .height_pct(h_pct)
                    .inset_left(Dimension::Percent(2.0))
                    .width_pct(96.0)
                    .bg(t.status.accent.subtle)
                    .border(1.0, crate::components::roles::accent_indicator(&t))
                    .radius(t.radius.sm)
            })
        },
    ));

    for seg in spec.segments {
        let Some(ev) = spec.events.get(seg.event_idx).cloned() else {
            continue;
        };
        let raw_left_pct = (seg.col_index as f32 / seg.col_count as f32) * 100.0;
        let width_pct = (seg.col_span as f32 / seg.col_count as f32) * 100.0;
        let left_pct = if spec.is_rtl {
            (100.0 - raw_left_pct - width_pct).max(0.0)
        } else {
            raw_left_pct
        };
        let top_pct = seg.top_pct;
        let height_pct = seg.height_pct;
        let is_sel = spec.selected_id == Some(ev.id.as_str());
        let ev_id = ev.id.clone();
        let ev_id_drag = ev.id.clone();
        let ev_id_resize_start = ev.id.clone();
        let ev_id_resize = ev.id.clone();
        let ev_select = ev.clone();
        let on_select_event = spec.on_select_event;
        let select_cb = Callback::new(move |()| {
            let _ = sched.select_event(&ev_id);
            if let Some(cb) = on_select_event {
                let _ = cb.try_call(ev_select.clone());
            }
        });

        let inner_view = if let Some(custom) = spec.render_event {
            custom
                .try_render(ScheduleEventRenderContext {
                    event: ev.clone(),
                    selected: is_sel,
                    select: select_cb,
                })
                .unwrap_or_else(|| Text(ev.title.clone()).into_any_view())
        } else {
            Text(ev.title.clone())
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_size(t.typography.caption.size)
                        .line_height_ratio(t.typography.caption.line_height)
                        .font_weight(600)
                })
                .into_any_view()
        };

        let vis_start_min = seg.visible_start_min;
        let vis_dur = seg.visible_end_min.saturating_sub(seg.visible_start_min);
        let continues_before = seg.continues_before;
        let continues_after = seg.continues_after;
        let ev_start_date = ev.start_date;
        let ev_start_min = ev.start_min;
        let ev_draggable = ev.draggable;
        let tone = ev.tone;
        let mut card = Node::new()
            .test_id(format!("schedule-event-{}", ev.id))
            .data_slot("schedule-event")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .label(ev.title.clone())
                    .selected(if is_sel {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    }),
            )
            .with(InteractionProps::new().focusable(true))
            .on_press(move |_| {
                let _ = select_cb.try_call(());
            })
            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                if cx.event().pointer_button() != 0 {
                    return;
                }
                if !ev_draggable {
                    cx.stop_propagation();
                    return;
                }
                if capture_target.peek().is_some()
                    || sched.with_state(|s| s.drag_session.is_some())
                {
                    return;
                }
                let grab_in_seg = cx.event().target_norm_y().map_or(0, |ny| {
                    (ny.clamp(0.0, 1.0) * f32::from(vis_dur)).round() as i32
                });
                let grab = if continues_before {
                    let day_delta = (crate::components::date::input::days_from_civil(day)
                        - crate::components::date::input::days_from_civil(ev_start_date))
                        as i32;
                    day_delta * 1440 + i32::from(vis_start_min) + grab_in_seg
                        - i32::from(ev_start_min)
                } else {
                    i32::from(vis_start_min) + grab_in_seg - i32::from(ev_start_min)
                };
                let _ = sched.update(|s| s.begin_drag(&ev_id_drag, ScheduleDragMode::Move, grab));
            })
            .style(move || {
                let t = use_theme();
                let (bg, border, _) = tone.colors(&t);
                TypedStyle::new()
                    .position(Position::Absolute)
                    .inset_top(Dimension::Percent(top_pct))
                    .height_pct(height_pct)
                    .inset_left(Dimension::Percent(left_pct))
                    .width_pct(width_pct)
                    .padding_xy(t.spacing.xs, 2.0)
                    .bg(bg)
                    .border(1.0, if is_sel { t.border.focus } else { border })
                    .outline(if is_sel { 2.0 } else { 0.0 }, t.border.focus)
                    .radius(t.radius.sm)
            })
            .child(inner_view);

        if ev.resizable && !continues_before {
            card = card.child(
                Node::new()
                    .test_id(format!("schedule-resize-start-{}", ev.id))
                    .data_slot("schedule-resize-handle-start")
                    .on_pointer(InteractionEvent::PointerDown, move |cx| {
                        if cx.event().pointer_button() != 0 || capture_target.peek().is_some() {
                            return;
                        }
                        let _ = sched.update(|s| {
                            s.begin_drag(&ev_id_resize_start, ScheduleDragMode::ResizeStart, 0)
                        });
                    })
                    .style(move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .position(Position::Absolute)
                            .inset_top_px(0.0)
                            .inset_left(Dimension::Percent(0.0))
                            .width_pct(100.0)
                            .min_height_px(6.0)
                            .bg(t.border.subtle)
                    }),
            );
        }
        if ev.resizable && !continues_after {
            card = card.child(
                Node::new()
                    .test_id(format!("schedule-resize-end-{}", ev.id))
                    .data_slot("schedule-resize-handle")
                    .on_pointer(InteractionEvent::PointerDown, move |cx| {
                        if cx.event().pointer_button() != 0 || capture_target.peek().is_some() {
                            return;
                        }
                        let _ = sched.update(|s| {
                            s.begin_drag(&ev_id_resize, ScheduleDragMode::ResizeEnd, 0)
                        });
                    })
                    .style(move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .position(Position::Absolute)
                            .inset_bottom_px(0.0)
                            .inset_left(Dimension::Percent(0.0))
                            .width_pct(100.0)
                            .min_height_px(6.0)
                            .bg(t.border.subtle)
                    }),
            );
        }

        day_canvas = day_canvas.child(card);
    }

    day_canvas
}
