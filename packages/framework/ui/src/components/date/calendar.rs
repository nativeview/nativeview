//! Shared calendar dialog and trigger styling helpers for [`crate::DatePicker`] and
//! [`crate::DateRangePicker`].

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_i18n::{CalendarDate, NameWidth};
use nativeview_reactive::{untrack, Callback, CopyProp, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaLive, AriaRole, AriaTriState, Interaction, Overflow, OverflowWrap, OverlayLayer, TextAlign,
};
use nativeview_view::{
    AriaProps, EventListener, Node, OptTextProp, Text, TypedEventModifier, View,
};

use crate::components::date_picker_grid::CalendarMonthGrid;
use crate::components::html_tables::OverlaySpec;
use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::overlays::anchored_position_data;
use crate::components::roles::{calendar_day_colors, ControlColors};
use crate::positioning::{ComputedPosition, PositionOptions};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{use_theme, Layer, Theme};

pub(crate) const DEFAULT_FALLBACK_DATE: CalendarDate = CalendarDate {
    year: 2026,
    month: 1,
    day: 1,
};

#[inline]
fn iso_date(d: CalendarDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

#[derive(Clone)]
pub(crate) struct CalendarCallbacks {
    pub on_prev: Callback<()>,
    pub on_next: Callback<()>,
    pub on_select: Callback<CalendarDate>,
    pub on_grid_key: EventListener,
    pub on_hover_date: Option<Callback<CalendarDate>>,
    pub on_leave_grid: Option<Callback<()>>,
    pub on_close: Callback<()>,
}

/// Shared accessible calendar dialog renderer (`role="dialog"`, localized header, prev/next
/// controls, localized weekday headers ordered by `first_day_of_week`, 6×7 `role="grid"` /
/// `role="gridcell"`, top-layer `popover="auto"` + `OverlayLayer::Popover` anchoring).
///
/// The 7 weekday headers and 6×7 day cells are mounted once and reactively updated in-place via
/// `grid: Memo<CalendarMonthGrid>`, avoiding full grid teardown on month switches or hover moves.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_calendar_dialog(
    base_id: String,
    grid: Memo<CalendarMonthGrid>,
    weekday_width: CopyProp<NameWidth>,
    pos_fn: impl Fn() -> (PositionOptions, Option<ComputedPosition>) + Clone + 'static,
    disabled: CopyProp<bool>,
    cb: CalendarCallbacks,
) -> impl View {
    let trigger_id = format!("{base_id}-trigger");
    let dialog_id = format!("{base_id}-dialog");
    let month_label_id = format!("{base_id}-month-label");
    let grid_id = format!("{base_id}-grid");
    let header_tid = format!("{base_id}-header");
    let prev_tid = format!("{base_id}-prev-month");
    let next_tid = format!("{base_id}-next-month");
    let weekdays_tid = format!("{base_id}-weekdays");

    let nav_btn_style = move || {
        let theme = use_theme();
        let dis = disabled.get();
        let nav_dim = theme
            .scaled_control_px(30.0)
            .max(theme.typography.ui.line_height_px().ceil());
        let nav_min_w = nav_dim.min(52.0);
        with_pressable_states(
            TypedStyle::new()
                .min_width_px(nav_min_w)
                .min_height_px(nav_dim)
                .flex_shrink(0.0)
                .padding_xy(theme.spacing.xs, theme.spacing.xs)
                .justify_content(FlexJustify::Center)
                .align_items(FlexAlign::Center)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.sm,
                    opacity: if dis { 0.45 } else { 1.0 },
                    box_shadow: None,
                }),
            &theme,
            theme.surface.base,
            dis,
        )
    };
    let nav_text_style = || {
        let theme = use_theme();
        TypedStyle::new()
            .line_height_ratio(theme.typography.ui.line_height)
            .text_style(TypedTextStyle {
                color: theme.text.primary,
                font_size: theme.typography.ui.size,
                font_weight: 600,
                text_align: TextAlign::Center,
                opacity: 1.0,
            })
    };
    let row_style = || {
        let theme = use_theme();
        let cell_min_w = (theme.typography.ui.size * 1.55 + 10.0).max(34.0);
        let grid_min_w = cell_min_w * 7.0 + 12.0;
        TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(grid_min_w)
            .flex_shrink(0.0)
            .flex_row()
            .justify_content(FlexJustify::SpaceBetween)
            .gap(2.0)
    };

    let mut weekday_nodes = Vec::with_capacity(7);
    for idx in 0..7usize {
        let tid = format!("{base_id}-weekday-{idx}");
        weekday_nodes.push(
            Node::new()
                .test_id(tid)
                .aria(AriaProps::new().role(AriaRole::ColumnHeader))
                .style(move || {
                    let theme = use_theme();
                    let cell_min_w = (theme.typography.ui.size * 1.55 + 10.0).max(34.0);
                    let weekday_min_h = theme
                        .scaled_control_px(24.0)
                        .max(theme.typography.caption.line_height_px().ceil());
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width_px(cell_min_w)
                        .min_height_px(weekday_min_h)
                        .justify_content(FlexJustify::Center)
                        .align_items(FlexAlign::Center)
                })
                .child(
                    Text(move || {
                        let theme = use_theme();
                        let width = if theme.text_scale >= 2.0 {
                            NameWidth::Narrow
                        } else {
                            weekday_width.get()
                        };
                        grid.with(|g| g.weekday_labels(width)[idx])
                    })
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .line_height_ratio(theme.typography.caption.line_height)
                            .text_style(TypedTextStyle {
                                color: theme.text.tertiary,
                                font_size: theme.typography.caption.size,
                                font_weight: 600,
                                text_align: TextAlign::Center,
                                opacity: 1.0,
                            })
                    }),
                ),
        );
    }

    let mut week_nodes = Vec::with_capacity(6);
    for week_idx in 0..6usize {
        let week_tid = format!("{base_id}-week-{week_idx}");
        let mut cell_nodes = Vec::with_capacity(7);
        for day_idx in 0..7usize {
            let flat_idx = week_idx * 7 + day_idx;
            let b_id_cell = base_id.clone();
            let on_select = cb.on_select;
            let on_hover_date = cb.on_hover_date;

            let cell_data_mod = crate::components::html_tables::html_data_attrs_mod(move || {
                let c = grid.with(|g| g.cells[flat_idx]);
                vec![
                    ("date".to_owned(), iso_date(c.date)),
                    (
                        "in-month".to_owned(),
                        if c.in_current_month { "true" } else { "false" }.to_owned(),
                    ),
                    (
                        "today".to_owned(),
                        if c.is_today { "true" } else { "false" }.to_owned(),
                    ),
                    (
                        "in-range".to_owned(),
                        if c.is_in_range { "true" } else { "false" }.to_owned(),
                    ),
                    (
                        "range-start".to_owned(),
                        if c.is_range_start { "true" } else { "false" }.to_owned(),
                    ),
                    (
                        "range-end".to_owned(),
                        if c.is_range_end { "true" } else { "false" }.to_owned(),
                    ),
                    (
                        "focused".to_owned(),
                        if c.is_focused { "true" } else { "false" }.to_owned(),
                    ),
                ]
            });

            cell_nodes.push(
                Node::new()
                    .test_id(OptTextProp::Derived(Box::new(move || {
                        let iso = grid.with(|g| iso_date(g.cells[flat_idx].date));
                        Some(Cow::Owned(format!("{b_id_cell}-cell-{iso}")))
                    })))
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::GridCell)
                            .label(OptTextProp::Derived(Box::new(move || {
                                Some(Cow::Owned(grid.with(|g| iso_date(g.cells[flat_idx].date))))
                            })))
                            .selected(move || {
                                let c = grid.with(|g| g.cells[flat_idx]);
                                let ep = c.is_selected || c.is_range_start || c.is_range_end;
                                Some(if ep {
                                    AriaTriState::True
                                } else {
                                    AriaTriState::False
                                })
                            }),
                    )
                    .with(
                        InteractionProps::new()
                            .disabled(move || {
                                disabled.get() || grid.with(|g| g.cells[flat_idx].is_disabled)
                            })
                            .focusable(true)
                            .tab_index(move || {
                                let c = grid.with(|g| g.cells[flat_idx]);
                                let cell_dis = disabled.get() || c.is_disabled;
                                Some(if c.is_focused && !cell_dis { 0i16 } else { -1i16 })
                            }),
                    )
                    .with(cell_data_mod)
                    .style(move || {
                        let theme = use_theme();
                        let c = grid.with(|g| g.cells[flat_idx]);
                        let cell_disabled = disabled.get() || c.is_disabled;
                        let is_endpoint = c.is_selected || c.is_range_start || c.is_range_end;
                        let cell_min_w = (theme.typography.ui.size * 1.55 + 10.0).max(34.0);
                        let day_min_h = theme
                            .scaled_control_px(34.0)
                            .max(theme.typography.ui.line_height_px().ceil());
                        let ControlColors {
                            bg,
                            border_width: border_w,
                            border: border_col,
                            outline_width: outline_w,
                            outline_color: outline_col,
                            outline_offset: outline_off,
                            ..
                        } = calendar_day_colors(
                            &theme,
                            is_endpoint,
                            c.is_in_range,
                            c.is_today,
                            c.is_focused,
                            cell_disabled || !c.in_current_month,
                        );
                        with_pressable_states(
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_width_px(cell_min_w)
                                .min_height_px(day_min_h)
                                .padding_xy(2.0, 2.0)
                                .justify_content(FlexJustify::Center)
                                .align_items(FlexAlign::Center)
                                .surface(TypedSurfaceStyle {
                                    background: bg,
                                    border_width: border_w,
                                    border_color: border_col,
                                    border_radius: theme.radius.sm,
                                    opacity: if cell_disabled {
                                        0.35
                                    } else if !c.in_current_month {
                                        0.55
                                    } else {
                                        1.0
                                    },
                                    box_shadow: None,
                                })
                                .outline(outline_w, outline_col)
                                .outline_offset(outline_off),
                            &theme,
                            bg,
                            cell_disabled,
                        )
                    })
                    .on_pointer(InteractionEvent::PointerEnter, move |_| {
                        let c = untrack(|| grid.with(|g| g.cells[flat_idx]));
                        if !untrack(|| disabled.get())
                            && !c.is_disabled
                            && let Some(handler) = on_hover_date
                        {
                            let _ = handler.try_call(c.date);
                        }
                    })
                    .on_press(move |_| {
                        let c = untrack(|| grid.with(|g| g.cells[flat_idx]));
                        if !untrack(|| disabled.get()) && !c.is_disabled {
                            let _ = on_select.try_call(c.date);
                        }
                    })
                    .child(
                        Text(move || grid.with(|g| g.cells[flat_idx].date.day.to_string())).style(
                            move || {
                                let theme = use_theme();
                                let c = grid.with(|g| g.cells[flat_idx]);
                                let cell_disabled = disabled.get() || c.is_disabled;
                                let is_endpoint =
                                    c.is_selected || c.is_range_start || c.is_range_end;
                                let ControlColors { fg, .. } = calendar_day_colors(
                                    &theme,
                                    is_endpoint,
                                    c.is_in_range,
                                    c.is_today,
                                    c.is_focused,
                                    cell_disabled || !c.in_current_month,
                                );
                                TypedStyle::new()
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .text_style(TypedTextStyle {
                                        color: fg,
                                        font_size: theme.typography.ui.size,
                                        font_weight: if is_endpoint || c.is_today { 600 } else { 400 },
                                        text_align: TextAlign::Center,
                                        opacity: 1.0,
                                    })
                            },
                        ),
                    ),
            );
        }

        week_nodes.push(
            Node::new()
                .test_id(week_tid)
                .aria(AriaProps::new().role(AriaRole::Row))
                .style(row_style)
                .children(cell_nodes),
        );
    }

    let pos_for_mod = pos_fn.clone();
    let cal_mod = crate::components::html_tables::html_popover_mod(move || {
        let (pos_opts, computed) = pos_for_mod();
        let cal_data = anchored_position_data(pos_opts.placement, computed);
        (
            true,
            OverlaySpec::anchored(OverlayLayer::Popover, trigger_id.clone(), true, pos_opts),
            cal_data,
        )
    });

    let on_prev = cb.on_prev;
    let on_next = cb.on_next;
    let on_grid_key = cb.on_grid_key;
    let on_leave_grid = cb.on_leave_grid;
    let on_close = cb.on_close;

    let grid_node = Node::new()
        .debug_id(grid_id.clone())
        .test_id(grid_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Grid)
                .labelled_by(month_label_id.clone()),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_shrink(0.0)
                .overflow_x(Overflow::Auto)
                .flex_col()
                .gap(theme.spacing.xs)
        })
        .on_pointer(InteractionEvent::PointerLeave, move |_| {
            if let Some(handler) = on_leave_grid {
                let _ = handler.try_call(());
            }
        })
        .with(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                if !untrack(|| disabled.get()) {
                    on_grid_key(cx);
                }
            }),
        })
        .child(
            Node::new()
                .test_id(weekdays_tid)
                .aria(AriaProps::new().role(AriaRole::Row))
                .style(row_style)
                .children(weekday_nodes),
        )
        .children(week_nodes);

    Node::new()
        .debug_id(dialog_id.clone())
        .test_id(dialog_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Dialog)
                .labelled_by(month_label_id.clone()),
        )
        .with(InteractionProps::new().focusable(true).tab_index(-1i16))
        .with(cal_mod)
        .style(move || {
            let theme = use_theme();
            let (_, computed) = pos_fn();
            let mut dialog_style = TypedStyle::new()
                .flex_col()
                .min_width_px(0.0)
                .max_width_pct(100.0)
                .max_height_pct(85.0)
                .overflow_y(Overflow::Auto)
                .overflow_wrap(OverflowWrap::BreakWord)
                .padding(theme.spacing.md)
                .gap(theme.spacing.sm)
                .z_index(Layer::Popover.z())
                .surface(TypedSurfaceStyle {
                    background: theme.surface.overlay,
                    border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                    border_color: theme.border.default,
                    border_radius: theme.radius.lg,
                    opacity: 1.0,
                    box_shadow: theme.elevation.overlay,
                });
            if let Some(pos) = computed {
                if let Some(mw) = pos.max_width {
                    dialog_style = dialog_style.max_width_px(mw);
                }
                if let Some(mh) = pos.max_height {
                    dialog_style = dialog_style.max_height_px(mh);
                }
            }
            dialog_style
        })
        .on_custom("close", move |_| {
            let _ = on_close.try_call(());
        })
        .child(
            Node::new()
                .test_id(header_tid)
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_shrink(0.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .gap(theme.spacing.xs)
                })
                .child(
                    Node::new()
                        .test_id(prev_tid)
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label("Previous month"),
                        )
                        .with(
                            InteractionProps::new()
                                .disabled(disabled)
                                .focusable(true)
                                .tab_index(move || Some(if disabled.get() { -1i16 } else { 0i16 })),
                        )
                        .style(nav_btn_style)
                        .on_press(move |_| {
                            if !untrack(|| disabled.get()) {
                                let _ = on_prev.try_call(());
                            }
                        })
                        .child(Text("<").style(nav_text_style)),
                )
                .child(
                    Text(move || grid.with(|g| g.month_title(NameWidth::Wide)))
                        .debug_id(month_label_id.clone())
                        .test_id(month_label_id)
                        .aria(AriaProps::new().live(AriaLive::Polite))
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_width_px(0.0)
                                .overflow_wrap(OverflowWrap::BreakWord)
                                .line_height_ratio(theme.typography.body.line_height)
                                .text_style(TypedTextStyle {
                                    color: theme.text.primary,
                                    font_size: theme.typography.body.size,
                                    font_weight: 600,
                                    text_align: TextAlign::Center,
                                    opacity: 1.0,
                                })
                        }),
                )
                .child(
                    Node::new()
                        .test_id(next_tid)
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label("Next month"),
                        )
                        .with(
                            InteractionProps::new()
                                .disabled(disabled)
                                .focusable(true)
                                .tab_index(move || Some(if disabled.get() { -1i16 } else { 0i16 })),
                        )
                        .style(nav_btn_style)
                        .on_press(move |_| {
                            if !untrack(|| disabled.get()) {
                                let _ = on_next.try_call(());
                            }
                        })
                        .child(Text(">").style(nav_text_style)),
                ),
        )
        .child(grid_node)
}

pub(crate) fn build_trigger_styles(
    theme: &Theme,
    disabled: bool,
    has_value: bool,
) -> (TypedStyle, TypedStyle, TypedStyle, TypedStyle) {
    let wrap_style = TypedStyle::new()
        .flex_col()
        .width_pct(100.0)
        .min_width_px(0.0)
        .gap(theme.spacing.xs);
    let label_style = TypedStyle::new()
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.ui.line_height)
        .text_style(TypedTextStyle {
            color: theme.text.primary,
            font_size: theme.typography.ui.size,
            font_weight: 600,
            text_align: TextAlign::Left,
            opacity: 1.0,
        });
    let trig_bg = if disabled {
        theme.surface.subtle
    } else {
        theme.surface.base
    };
    let trigger_style = with_pressable_states(
        TypedStyle::new()
            .flex_row()
            .min_width_px(0.0)
            .justify_content(FlexJustify::SpaceBetween)
            .align_items(FlexAlign::Center)
            .min_height_px(theme.scaled_control_px(38.0))
            .padding_xy(theme.spacing.md, theme.spacing.sm)
            .surface(TypedSurfaceStyle {
                background: trig_bg,
                border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                border_color: theme.border.strong,
                border_radius: theme.radius.md,
                opacity: if disabled { 0.55 } else { 1.0 },
                box_shadow: None,
            }),
        theme,
        trig_bg,
        disabled,
    );
    let trigger_text_style = TypedStyle::new()
        .flex_shrink(1.0)
        .min_width_px(0.0)
        .line_height_ratio(theme.typography.body.line_height)
        .text_style(TypedTextStyle {
            color: if has_value {
                theme.text.primary
            } else {
                theme.text.tertiary
            },
            font_size: theme.typography.body.size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: if disabled { 0.55 } else { 1.0 },
        });
    (wrap_style, label_style, trigger_style, trigger_text_style)
}
