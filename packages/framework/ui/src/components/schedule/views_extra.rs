//! Month, Agenda, and `+N more` overflow popover subviews for [`TimeGridScheduleView`].

use nativeview_abi::{Dimension, FlexAlign, FlexDirection, FlexJustify};
use nativeview_i18n::CalendarDate;
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Position};
use nativeview_view::{AnyView, AriaProps, IntoAnyView, Node, Text, View};

use crate::components::interactive::InteractionProps;
use crate::components::schedule::layout::{
    effective_event_end_date, layout_agenda, layout_month_weeks,
};
use crate::components::schedule::state::{ScheduleHandle, ScheduleState};
use crate::components::schedule::types::ScheduleEvent;
use crate::components::schedule::view::ScheduleEventRenderContext;
use crate::theme::use_theme;

/// Formats a [`CalendarDate`] as `YYYY-MM-DD`.
#[inline]
pub fn format_iso_date(d: CalendarDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// Renders the 6-week Month calendar matrix with spanning bars and `+N more` triggers.
pub fn render_month_view(
    sched: ScheduleHandle,
    is_rtl: bool,
    on_select_event: Option<Callback<ScheduleEvent>>,
    render_event: Option<Callback<ScheduleEventRenderContext, AnyView>>,
) -> impl View {
    let (weeks, events, max_lanes, selected_id) = sched.with_state(|s| {
        let w = layout_month_weeks(
            s.anchor_date.year,
            s.anchor_date.month,
            &s.locale,
            &s.events,
            s.max_visible_lanes,
        );
        (
            w,
            s.events.clone(),
            s.max_visible_lanes,
            s.selected_event_id.clone(),
        )
    });
    let row_min_h = 26.0 + (max_lanes as f32) * 22.0 + 22.0;

    let mut container = Node::new()
        .test_id("schedule-month-grid")
        .aria(
            AriaProps::new()
                .role(AriaRole::Grid)
                .label("Month schedule"),
        )
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.xs)
                .width_pct(100.0)
        });

    for week in weeks {
        let mut week_box = Node::new().style(move || {
            TypedStyle::new()
                .position(Position::Relative)
                .flex_direction(FlexDirection::Column)
                .gap(2.0)
                .width_pct(100.0)
        });

        let mut row = Node::new()
            .aria(AriaProps::new().role(AriaRole::Row))
            .style(move || {
                let t = use_theme();
                TypedStyle::new()
                    .flex_direction(if is_rtl {
                        FlexDirection::RowReverse
                    } else {
                        FlexDirection::Row
                    })
                    .gap(t.spacing.xs)
                    .width_pct(100.0)
            });

        for d in week.days {
            let day_label = format!("{}", d.day);
            let mut cell = Node::new()
                .test_id(format!("schedule-month-day-{}", format_iso_date(d)))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::GridCell)
                        .label(format_iso_date(d)),
                )
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Column)
                        .justify_content(FlexJustify::SpaceBetween)
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .min_height_px(t.scaled_control_px(row_min_h))
                        .padding(t.spacing.xs)
                        .gap(2.0)
                        .bg(t.surface.base)
                        .border(1.0, t.border.subtle)
                        .radius(t.radius.sm)
                })
                .child(Text(day_label).style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                        .line_height_ratio(t.typography.caption.line_height)
                        .font_weight(600)
                }));

            if let Some(ov) = week.overflows.iter().find(|o| o.day == d) {
                let ov_lbl = format!("+{} more", ov.hidden_count);
                cell = cell.child(
                    Node::new()
                        .test_id(format!("schedule-month-more-{}", format_iso_date(d)))
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label(ov_lbl.clone()),
                        )
                        .with(InteractionProps::new().focusable(true))
                        .on_press(move |_| {
                            let _ = sched.update(|s| s.open_overflow(d));
                        })
                        .child(Text(ov_lbl).style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .color(t.text.tertiary)
                                .font_size(t.typography.caption.size)
                                .line_height_ratio(t.typography.caption.line_height)
                                .font_weight(600)
                        })),
                );
            }
            row = row.child(cell);
        }
        week_box = week_box.child(row);

        // Multi-day spanning bars placed across the week row by `(start_col, span_cols, lane)`.
        for bar in &week.bars {
            if let Some(ev) = events.get(bar.event_idx).cloned() {
                let ev_id = ev.id.clone();
                let ev_cb = ev.clone();
                let is_sel = selected_id.as_deref() == Some(ev.id.as_str());
                let tone = ev.tone;
                let raw_left_pct = (bar.start_col as f32 / 7.0) * 100.0;
                let width_pct = (bar.span_cols as f32 / 7.0) * 100.0;
                let left_pct = if is_rtl {
                    (100.0 - raw_left_pct - width_pct).max(0.0)
                } else {
                    raw_left_pct
                };
                let bar_lane = bar.lane;
                let title_text = ev.title.clone();
                let select_cb = Callback::new(move |()| {
                    let _ = sched.select_event(&ev_id);
                    if let Some(cb) = on_select_event {
                        let _ = cb.try_call(ev_cb.clone());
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
                        })
                        .into_any_view()
                };
                week_box = week_box.child(
                    Node::new()
                        .test_id(format!("schedule-month-event-{}", ev.id))
                        .aria(AriaProps::new().role(AriaRole::Button).label(title_text))
                        .with(InteractionProps::new().focusable(true))
                        .on_press(move |_| {
                            let _ = select_cb.try_call(());
                        })
                        .style(move || {
                            let t = use_theme();
                            let (bg, border, _) = tone.colors(&t);
                            let lane_h = t.scaled_control_px(22.0);
                            let top_px = lane_h + bar_lane as f32 * lane_h;
                            TypedStyle::new()
                                .position(Position::Absolute)
                                .inset_top_px(top_px)
                                .inset_left(Dimension::Percent(left_pct))
                                .width_pct(width_pct)
                                .padding_xy(4.0, 2.0)
                                .radius(t.radius.sm)
                                .bg(bg)
                                .border(1.0, if is_sel { t.border.focus } else { border })
                        })
                        .child(inner),
                );
            }
        }
        container = container.child(week_box);
    }
    container
}

/// Renders the chronological 14-day Agenda list view.
pub fn render_agenda_view(
    sched: ScheduleHandle,
    on_select_event: Option<Callback<ScheduleEvent>>,
    render_event: Option<Callback<ScheduleEventRenderContext, AnyView>>,
) -> impl View {
    let (groups, events, selected_id) = sched.with_state(|s| {
        (
            layout_agenda(s.anchor_date, 14, &s.events),
            s.events.clone(),
            s.selected_event_id.clone(),
        )
    });

    let mut list = Node::new()
        .test_id("schedule-agenda-list")
        .aria(AriaProps::new().role(AriaRole::List).label("Agenda"))
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.sm)
                .width_pct(100.0)
        });

    if groups.is_empty() {
        return list.child(Text("No scheduled events").style(move || {
            let t = use_theme();
            TypedStyle::new()
                .color(t.text.tertiary)
                .font_size(t.typography.body.size)
                .line_height_ratio(t.typography.body.line_height)
        }));
    }

    for grp in groups {
        let mut section = Node::new()
            .style(move || {
                let t = use_theme();
                TypedStyle::new()
                    .flex_direction(FlexDirection::Column)
                    .gap(t.spacing.xs)
            })
            .child(Text(format_iso_date(grp.day)).style(move || {
                let t = use_theme();
                TypedStyle::new()
                    .color(t.text.secondary)
                    .font_size(t.typography.label.size)
                    .line_height_ratio(t.typography.label.line_height)
                    .font_weight(600)
            }));

        for idx in grp.event_indices {
            if let Some(ev) = events.get(idx).cloned() {
                let ev_id = ev.id.clone();
                let ev_cb = ev.clone();
                let is_sel = selected_id.as_deref() == Some(ev.id.as_str());
                let tone = ev.tone;
                let title_text = ev.title.clone();
                let time_str = if ev.all_day {
                    "All day".to_owned()
                } else {
                    format!(
                        "{:02}:{:02}–{:02}:{:02}",
                        ev.start_min / 60,
                        ev.start_min % 60,
                        ev.end_min / 60,
                        ev.end_min % 60
                    )
                };
                let select_cb = Callback::new(move |()| {
                    let _ = sched.select_event(&ev_id);
                    if let Some(cb) = on_select_event {
                        let _ = cb.try_call(ev_cb.clone());
                    }
                });
                let mut item_node = Node::new()
                    .test_id(format!("schedule-agenda-event-{}", ev.id))
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::ListItem)
                            .label(title_text.clone()),
                    )
                    .with(InteractionProps::new().focusable(true))
                    .on_press(move |_| {
                        let _ = select_cb.try_call(());
                    })
                    .style(move || {
                        let t = use_theme();
                        let (bg, border, _) = tone.colors(&t);
                        TypedStyle::new()
                            .flex_direction(FlexDirection::Row)
                            .justify_content(FlexJustify::SpaceBetween)
                            .padding_xy(t.spacing.sm, t.spacing.xs)
                            .radius(t.radius.md)
                            .bg(bg)
                            .border(1.0, if is_sel { t.border.focus } else { border })
                    });
                if let Some(custom) = render_event {
                    let body = custom
                        .try_render(ScheduleEventRenderContext {
                            event: ev.clone(),
                            selected: is_sel,
                            select: select_cb,
                        })
                        .unwrap_or_else(|| Text(title_text).into_any_view());
                    item_node = item_node.child(body);
                } else {
                    item_node = item_node
                        .child(Text(title_text).style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .color(t.text.primary)
                                .font_size(t.typography.ui.size)
                                .line_height_ratio(t.typography.ui.line_height)
                                .font_weight(500)
                        }))
                        .child(Text(time_str).style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .color(t.text.secondary)
                                .font_size(t.typography.caption.size)
                                .line_height_ratio(t.typography.caption.line_height)
                        }));
                }
                section = section.child(item_node);
            }
        }
        list = list.child(section);
    }
    list
}

/// Renders the `+N more` overflow dialog listing every event intersecting the selected day.
pub fn render_overflow_popover(
    sched: ScheduleHandle,
    on_select_event: Option<Callback<ScheduleEvent>>,
) -> impl View {
    let (day_opt, matching) = sched.with_state(|s| {
        let day = s.overflow_popover_day;
        let list: Vec<ScheduleEvent> = day
            .map(|d| {
                s.events
                    .iter()
                    .filter(|ev| ev.start_date <= d && d <= effective_event_end_date(ev))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        (day, list)
    });
    let header = day_opt.map(format_iso_date).unwrap_or_default();

    #[cfg(feature = "overlays")]
    let overlay_mod = crate::parts::html_popover_mod(move || {
        (
            true,
            crate::components::html_tables::OverlaySpec::non_modal_dialog(true, true)
                .with_light_dismiss(true),
            Vec::new(),
        )
    });
    #[cfg(not(feature = "overlays"))]
    let overlay_mod = nativeview_view::table_fn(|tx, node| {
        tx.edit::<nativeview_tables::tables::Overlay>(node)
            .layer(nativeview_tables::tables::OverlayLayer::Hint)
            .options(
                nativeview_tables::tables::OverlayFlags::OPEN
                    | nativeview_tables::tables::OverlayFlags::CLOSE_ON_ESCAPE
                    | nativeview_tables::tables::OverlayFlags::LIGHT_DISMISS,
            );
    });
    let mut dialog = Node::new()
        .test_id("schedule-overflow-popover")
        .with(overlay_mod)
        .on_custom("close", move |_| {
            let _ = sched.update(ScheduleState::close_overflow);
        })
        .aria(
            AriaProps::new()
                .role(AriaRole::Dialog)
                .label(format!("Events on {header}")),
        )
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .position(Position::Absolute)
                .inset_top_px(t.scaled_control_px(44.0))
                .inset_left(Dimension::Percent(5.0))
                .min_width_px(t.scaled_control_px(220.0))
                .max_width_px(t.scaled_control_px(320.0))
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.xs)
                .padding(t.spacing.sm)
                .bg(t.surface.overlay)
                .border(1.0, t.border.strong)
                .radius(t.radius.md)
        })
        .child(
            Node::new()
                .style(move || {
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                })
                .child(Text(header).style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_size(t.typography.label.size)
                        .line_height_ratio(t.typography.label.line_height)
                        .font_weight(600)
                }))
                .child(
                    Node::new()
                        .test_id("schedule-overflow-close")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label("Close overflow"),
                        )
                        .with(InteractionProps::new().focusable(true))
                        .on_press(move |_| {
                            let _ = sched.update(ScheduleState::close_overflow);
                        })
                        .child(Text("Close").style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .color(t.text.secondary)
                                .font_size(t.typography.caption.size)
                                .line_height_ratio(t.typography.caption.line_height)
                        })),
                ),
        );

    for ev in matching {
        let ev_id = ev.id.clone();
        let ev_cb = ev.clone();
        dialog = dialog.child(
            Node::new()
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label(ev.title.clone()),
                )
                .with(InteractionProps::new().focusable(true))
                .on_press(move |_| {
                    let _ = sched.select_event(&ev_id);
                    let _ = sched.update(ScheduleState::close_overflow);
                    if let Some(cb) = on_select_event {
                        let _ = cb.try_call(ev_cb.clone());
                    }
                })
                .child(Text(ev.title).style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_size(t.typography.ui.size)
                        .line_height_ratio(t.typography.ui.line_height)
                })),
        );
    }
    dialog
}
