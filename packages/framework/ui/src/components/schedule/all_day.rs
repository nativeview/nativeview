//! All-day spanning bar strip subview for [`crate::components::schedule::TimeGridScheduleView`].

use nativeview_abi::{Dimension, FlexDirection, InteractionEvent};
use nativeview_i18n::CalendarDate;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Position};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, Text, View};

use crate::components::date::input::{add_days, days_from_civil};
use crate::components::interactive::InteractionProps;
use crate::components::schedule::layout::{AllDaySpanBar, DayOverflow};
use crate::components::schedule::state::{ScheduleHandle, ScheduleState};
use crate::components::schedule::types::{ScheduleAction, ScheduleDragMode, ScheduleEvent};
use crate::components::schedule::view::ScheduleEventRenderContext;
use crate::components::schedule::views_extra::format_iso_date;
use crate::theme::use_theme;

/// Renders the gutter-aligned all-day spanning bar strip with lane packing, `+N more` triggers,
/// and pointer-captured drag/conversion handling.
#[allow(clippy::too_many_arguments)]
pub fn render_all_day_strip(
    sched: ScheduleHandle,
    is_rtl: bool,
    bars: &[AllDaySpanBar],
    overflows: &[DayOverflow],
    events: &[ScheduleEvent],
    visible_days: &[CalendarDate],
    selected_id: Option<&str>,
    grid_height: f32,
    capture_target: LocalSignal<Option<(u32, NodeId)>>,
    all_day_body_rect: LocalSignal<(f32, f32, f32, f32)>,
    days_body_rect: LocalSignal<(f32, f32, f32, f32)>,
    scroll_top: LocalSignal<f32>,
    viewport_h: LocalSignal<f32>,
    on_select_event: Option<Callback<ScheduleEvent>>,
    on_move_event: Option<Callback<ScheduleEvent>>,
    on_resize_event: Option<Callback<ScheduleEvent>>,
    render_event: Option<Callback<ScheduleEventRenderContext, AnyView>>,
) -> impl View + use<> {
    let col_count = visible_days.len().max(1);
    let visible_days_drop = visible_days.to_vec();
    let max_lanes = bars.iter().map(|b| b.lane + 1).max().unwrap_or(1);
    let has_overflows = !overflows.is_empty();

    let mut all_day_bars_layer = Node::new()
        .on_layout(move |cx| {
            let ev = cx.event();
            if ev.width() > 1.0 && ev.height() > 1.0 {
                let _ = all_day_body_rect.try_set((ev.x(), ev.y(), ev.width(), ev.height()));
            }
        })
        .style(move || {
            let t = use_theme();
            let lane_h = t.scaled_control_px(24.0);
            let overflow_h = if has_overflows { lane_h } else { 0.0 };
            let strip_inner_h =
                (max_lanes as f32 * lane_h + overflow_h).max(t.scaled_control_px(28.0));
            TypedStyle::new()
                .position(Position::Relative)
                .flex_grow(1.0)
                .min_width_px(0.0)
                .min_height_px(strip_inner_h)
        });

    for bar in bars {
        let Some(ev) = events.get(bar.event_idx).cloned() else {
            continue;
        };
        let ev_id = ev.id.clone();
        let ev_id_drag = ev.id.clone();
        let ev_for_cb = ev.clone();
        let is_sel = selected_id == Some(ev.id.as_str());
        let raw_left_pct = (bar.start_col as f32 / col_count as f32) * 100.0;
        let width_pct = (bar.span_cols as f32 / col_count as f32) * 100.0;
        let left_pct = if is_rtl {
            (100.0 - raw_left_pct - width_pct).max(0.0)
        } else {
            raw_left_pct
        };
        let bar_lane = bar.lane;
        let title_text = ev.title.clone();
        let tone = ev.tone;
        let bar_start_day = visible_days[bar.start_col.min(visible_days.len().saturating_sub(1))];
        let bar_span_cols = bar.span_cols.max(1);
        let ev_start_date = ev.start_date;
        let select_cb = Callback::new(move |()| {
            let _ = sched.select_event(&ev_id);
            if let Some(cb) = on_select_event {
                let _ = cb.try_call(ev_for_cb.clone());
            }
        });
        let inner = if let Some(custom) = render_event {
            custom
                .try_render(ScheduleEventRenderContext {
                    event: ev.clone(),
                    selected: is_sel,
                    select: select_cb,
                })
                .unwrap_or_else(|| Text(title_text.clone()).into_any_view())
        } else {
            Text(title_text.clone())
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
        all_day_bars_layer = all_day_bars_layer.child(
            Node::new()
                .test_id(format!("schedule-all-day-{}", ev.id))
                .aria(AriaProps::new().role(AriaRole::Button).label(title_text))
                .with(InteractionProps::new().focusable(true))
                .on_press(move |_| {
                    let _ = select_cb.try_call(());
                })
                .on_pointer(InteractionEvent::PointerDown, move |cx| {
                    if cx.event().pointer_button() != 0 || capture_target.peek().is_some() {
                        return;
                    }
                    let grab_col = cx.event().target_norm_x().map_or(0i64, |nx| {
                        let raw = ((nx.clamp(0.0, 0.9999)) * bar_span_cols as f32).floor() as usize;
                        let col = if is_rtl {
                            bar_span_cols - 1 - raw.min(bar_span_cols - 1)
                        } else {
                            raw
                        };
                        col as i64
                    });
                    let clicked_day = add_days(bar_start_day, grab_col);
                    let grab_day_offset =
                        (days_from_civil(clicked_day) - days_from_civil(ev_start_date)).max(0);
                    let _ = sched.update(|s| {
                        s.begin_drag_with_day_offset(
                            &ev_id_drag,
                            ScheduleDragMode::Move,
                            0,
                            grab_day_offset,
                        )
                    });
                })
                .style(move || {
                    let t = use_theme();
                    let (bg, border, _) = tone.colors(&t);
                    let top_px = bar_lane as f32 * t.scaled_control_px(24.0);
                    TypedStyle::new()
                        .position(Position::Absolute)
                        .inset_top_px(top_px)
                        .inset_left(Dimension::Percent(left_pct))
                        .width_pct(width_pct)
                        .padding_xy(t.spacing.xs, 2.0)
                        .radius(t.radius.sm)
                        .bg(bg)
                        .border(1.0, if is_sel { t.border.focus } else { border })
                        .outline(if is_sel { 2.0 } else { 0.0 }, t.border.focus)
                })
                .child(inner),
        );
    }

    for ov in overflows {
        let ov_day = ov.day;
        let ov_col = visible_days.iter().position(|&d| d == ov_day).unwrap_or(0);
        let raw_ov_left = (ov_col as f32 / col_count as f32) * 100.0;
        let ov_width_pct = (1.0 / col_count as f32) * 100.0;
        let ov_left_pct = if is_rtl {
            (100.0 - raw_ov_left - ov_width_pct).max(0.0)
        } else {
            raw_ov_left
        };
        let lbl = format!("+{} more", ov.hidden_count);
        all_day_bars_layer = all_day_bars_layer.child(
            Node::new()
                .test_id(format!("schedule-overflow-{}", format_iso_date(ov_day)))
                .aria(AriaProps::new().role(AriaRole::Button).label(lbl.clone()))
                .with(InteractionProps::new().focusable(true))
                .on_press(move |_| {
                    let _ = sched.update(|s| s.open_overflow(ov_day));
                })
                .style(move || {
                    let t = use_theme();
                    let ov_top_px = max_lanes as f32 * t.scaled_control_px(24.0);
                    TypedStyle::new()
                        .position(Position::Absolute)
                        .inset_top_px(ov_top_px)
                        .inset_left(Dimension::Percent(ov_left_pct))
                        .width_pct(ov_width_pct)
                        .padding_xy(t.spacing.xs, 2.0)
                        .radius(t.radius.sm)
                        .bg(t.surface.base)
                        .border(1.0, t.border.default)
                })
                .child(Text(lbl).style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                        .line_height_ratio(t.typography.caption.line_height)
                })),
        );
    }

    Node::new()
        .test_id("schedule-all-day-strip")
        .data_slot("schedule-all-day")
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if cx.event().pointer_button() != 0 || capture_target.peek().is_some() {
                return;
            }
            if sched.with_state(|s| s.drag_session.is_some()) {
                let _ =
                    capture_target.try_set(Some((cx.event().pointer_id(), cx.current_target())));
                let _ = cx.set_pointer_capture(cx.current_target());
            }
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            if capture_target.peek().map(|(pid, _)| pid) != Some(cx.event().pointer_id())
                || visible_days_drop.is_empty()
            {
                return;
            }
            if sched.with_state(|s| s.drag_session.is_none()) {
                let _ = capture_target.try_set(None);
                let _ = cx.release_pointer_capture(cx.current_target());
                return;
            }
            let (ax, ay, aw, ah) = all_day_body_rect.peek();
            let (_, dy, _, dh) = days_body_rect.peek();
            let st = scroll_top.peek();
            let vh = viewport_h.peek();
            let nx = if aw > 1.0 {
                (cx.event().x() - ax) / aw
            } else {
                cx.event().target_norm_x().unwrap_or(0.0)
            };
            let raw_idx =
                ((nx.clamp(0.0, 0.9999)) * visible_days_drop.len() as f32).floor() as usize;
            let clamped_idx = raw_idx.min(visible_days_drop.len() - 1);
            let idx = if is_rtl {
                visible_days_drop.len() - 1 - clamped_idx
            } else {
                clamped_idx
            };
            let target_day = visible_days_drop[idx];
            let below_strip = if dh > 1.0 {
                cx.event().y() >= dy
            } else {
                ah > 1.0 && cx.event().y() > ay + ah
            };
            let py = if !below_strip {
                0.0
            } else if dh > 1.0 {
                (cx.event().y() - dy + st).clamp(0.0, grid_height)
            } else {
                (cx.event().y() - (ay + ah) + st).clamp(0.0, grid_height)
            };
            sched.update(|s| {
                if s.drag_session.is_some() {
                    s.update_drag(target_day, py, st, vh, !below_strip);
                }
            });
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            if capture_target.peek().map(|(pid, _)| pid) != Some(cx.event().pointer_id()) {
                return;
            }
            let _ = capture_target.try_set(None);
            let _ = cx.release_pointer_capture(cx.current_target());
            let act = sched.update(ScheduleState::commit_drag);
            match act {
                ScheduleAction::EventMoved(ev) | ScheduleAction::EventConverted(ev) => {
                    if let Some(cb) = on_move_event {
                        let _ = cb.try_call(ev);
                    }
                }
                ScheduleAction::EventResized(ev) => {
                    if let Some(cb) = on_resize_event {
                        let _ = cb.try_call(ev);
                    }
                }
                _ => {}
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |cx| {
            if capture_target.peek().map(|(pid, _)| pid) != Some(cx.event().pointer_id()) {
                return;
            }
            let _ = capture_target.try_set(None);
            let _ = cx.release_pointer_capture(cx.current_target());
            sched.update(ScheduleState::cancel_drag);
        })
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .gap(t.spacing.xs)
                .padding(t.spacing.xs)
                .bg(t.surface.sunken)
                .border(1.0, t.border.subtle)
                .radius(t.radius.md)
        })
        .child(Node::new().style(move || {
            let t = use_theme();
            TypedStyle::new()
                .min_width_px(t.scaled_control_px(52.0))
                .flex_shrink(0.0)
        }))
        .child(all_day_bars_layer)
}
