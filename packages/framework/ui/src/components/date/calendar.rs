//! Shared calendar dialog and trigger styling helpers for [`crate::DatePicker`] and
//! [`crate::DateRangePicker`].

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_i18n::{CalendarDate, NameWidth};
use nativeview_reactive::{Callback, CopyProp, Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaLive, AriaRole, AriaTriState, Interaction, Overflow, OverflowWrap, OverlayLayer, TextAlign,
};
use nativeview_view::{
    AriaProps, EventListener, Node, OptTextProp, Text, TextProp, TypedEventModifier, View,
};

use crate::components::date_picker_grid::CalendarMonthGrid;
use crate::components::interactive::{InteractionProps, with_pressable_states};
use crate::components::overlays::{anchored_position_data, apply_anchored_viewport_bounds};
use crate::components::roles::{ControlColors, calendar_day_colors};
use crate::parts::OverlaySpec;
use crate::positioning::{ComputedPosition, PositionOptions};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::{Layer, use_theme};

/// Default fallback date (`2026-01-01`) when no `today` or `value` is supplied.
pub const DEFAULT_FALLBACK_DATE: CalendarDate = CalendarDate {
    year: 2026,
    month: 1,
    day: 1,
};

/// How far the focus ring reaches out of a day.
const RING: f32 = 4.0;

#[inline]
fn iso_date(d: CalendarDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// Callbacks wired into [`render_calendar_dialog`] for month stepping, date selection,
/// keyboard navigation, hover range previews, and dismissal.
#[derive(Clone)]
pub struct CalendarCallbacks {
    /// Navigate to the previous calendar month.
    pub on_prev: Callback<()>,
    /// Navigate to the next calendar month.
    pub on_next: Callback<()>,
    /// Select a day cell.
    pub on_select: Callback<CalendarDate>,
    /// Keydown listener on the `role="grid"` body. Without one, nothing in the calendar takes the focus: it stays in the
    /// field below which the calendar opened, and the keys do too.
    pub on_grid_key: Option<EventListener>,
    /// Optional hover callback for date-range previewing.
    pub on_hover_date: Option<Callback<CalendarDate>>,
    /// Optional pointer-leave callback clearing range hover preview.
    pub on_leave_grid: Option<Callback<()>>,
    /// Dismiss the calendar popover dialog.
    pub on_close: Callback<()>,
}

/// What screen readers call the buttons of the calendar.
pub struct CalendarLabels {
    /// The one that goes to the month before.
    pub previous: TextProp,
    /// The one that goes to the month after.
    pub next: TextProp,
}

impl Default for CalendarLabels {
    fn default() -> Self {
        Self {
            previous: TextProp::Static("Previous month".into()),
            next: TextProp::Static("Next month".into()),
        }
    }
}

/// Shared accessible calendar dialog renderer (`role="dialog"`, localized header, prev/next
/// controls, localized weekday headers ordered by `first_day_of_week`, 6×7 `role="grid"` /
/// `role="gridcell"`, top-layer `popover="auto"` + `OverlayLayer::Popover` anchoring).
///
/// The 7 weekday headers and 6×7 day cells are mounted once and reactively updated in-place via
/// `grid: Memo<CalendarMonthGrid>`, avoiding full grid teardown on month switches or hover moves.
#[allow(clippy::too_many_arguments)]
pub fn render_calendar_dialog(
    base_id: String,
    grid: Memo<CalendarMonthGrid>,
    weekday_width: CopyProp<NameWidth>,
    pos_fn: impl Fn() -> (PositionOptions, Option<ComputedPosition>) + Clone + 'static,
    disabled: CopyProp<bool>,
    labels: CalendarLabels,
    cb: CalendarCallbacks,
) -> impl View {
    let has_keys = cb.on_grid_key.is_some();
    let focus = move || {
        InteractionProps::new()
            .focusable(has_keys)
            .keep_focus_on_press(!has_keys)
    };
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

            let cell_data_mod = crate::parts::html_data_attrs_mod(move || {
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
                        focus()
                            .disabled(move || {
                                disabled.get() || grid.with(|g| g.cells[flat_idx].is_disabled)
                            })
                            .tab_index(move || {
                                let c = grid.with(|g| g.cells[flat_idx]);
                                let cell_dis = disabled.get() || c.is_disabled;
                                has_keys.then_some(if c.is_focused && !cell_dis {
                                    0i16
                                } else {
                                    -1i16
                                })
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
                                        font_weight: if is_endpoint || c.is_today {
                                            600
                                        } else {
                                            400
                                        },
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
    let cal_mod = crate::parts::html_popover_mod(move || {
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
        .with(focus().tab_index(has_keys.then_some(0i16)))
        .style(move || {
            let theme = use_theme();
            // What scrolls also cuts off, so the ring around a day at the edge needs room inside.
            TypedStyle::new()
                .padding(RING)
                .margin_top(-RING)
                .margin_right(-RING)
                .margin_bottom(-RING)
                .margin_left(-RING)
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
        .with(
            on_grid_key.map(|on_grid_key| TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    if !untrack(|| disabled.get()) {
                        on_grid_key(cx);
                    }
                }),
            }),
        )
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
        .with(focus().tab_index(has_keys.then_some(-1i16)))
        .with(cal_mod)
        .style(move || {
            let theme = use_theme();
            let (_, computed) = pos_fn();
            let dialog_style = TypedStyle::new()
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
            apply_anchored_viewport_bounds(dialog_style, computed)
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
                                .label(labels.previous),
                        )
                        .with(focus().disabled(disabled).tab_index(move || {
                            has_keys.then_some(if disabled.get() { -1i16 } else { 0i16 })
                        }))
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
                        .aria(AriaProps::new().role(AriaRole::Button).label(labels.next))
                        .with(focus().disabled(disabled).tab_index(move || {
                            has_keys.then_some(if disabled.get() { -1i16 } else { 0i16 })
                        }))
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

/// Resolves [`crate::recipes::DatePickerSlots`] from the active recipe theme.
pub fn resolve_dp(open: bool, disabled: bool) -> crate::recipes::DatePickerSlots {
    use crate::recipes::{DatePickerRecipe, DatePickerRecipeProps, try_use_recipe_theme};
    use nativeview_style::SlotRecipe;
    let props = DatePickerRecipeProps { open, disabled };
    match try_use_recipe_theme() {
        Some(sig) => sig.with(|rt| rt.resolve_date_picker(&props)),
        None => DatePickerRecipe.resolve_slots(&props),
    }
}

/// Computes anchored popover positioning options and coordinates for a calendar dialog.
pub fn dp_pos(
    anchor_rect: nativeview_reactive::CopyProp<Option<crate::positioning::Rect>>,
    overlay_size: nativeview_reactive::CopyProp<Option<crate::positioning::Size>>,
    viewport: nativeview_reactive::CopyProp<Option<crate::positioning::Viewport>>,
    position_options: nativeview_reactive::CopyProp<Option<crate::positioning::PositionOptions>>,
) -> (
    crate::positioning::PositionOptions,
    Option<crate::positioning::ComputedPosition>,
) {
    use crate::components::overlays::resolve_anchored_position;
    use crate::positioning::{Placement, PositionOptions, Size};
    let opts = position_options
        .get()
        .unwrap_or_else(|| PositionOptions::new(Placement::BottomStart).with_offset(6.0));
    let est = use_theme().text_scale.clamp(1.0, 2.5);
    let computed = resolve_anchored_position(
        anchor_rect.get(),
        overlay_size.get(),
        viewport.get(),
        Some(opts.clone()),
        Size::new(300.0 * est, 320.0 * est),
    );
    (opts, computed)
}

/// A date picker's visible label (see [`FieldText::label_view`]).
pub fn dp_label_view(
    field: &crate::parts::FieldText,
    disabled_copy: nativeview_reactive::CopyProp<bool>,
    slot_label: nativeview_style::StyleSpec,
) -> impl View + use<> {
    field.label_view(
        "date-picker-label",
        move || {
            resolve_dp(false, disabled_copy.get())
                .label
                .merge(slot_label.clone())
        },
        None,
    )
}
