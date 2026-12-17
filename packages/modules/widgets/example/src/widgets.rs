//! `nativeview-view` widget components showcasing `nativeview-widgets-view` + all 5 widget
//! primitives (`nativeview-toggle`, `nativeview-progress`, `nativeview-date-text`,
//! `nativeview-gauge`, `nativeview-svg`).

use std::sync::LazyLock;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_date_text::DateTextMode;
use nativeview_gauge::GaugeStyle;
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_svg::{SvgPicture, SvgValue};
use nativeview_svg_macros::svg_picture;
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, Card, DateText, Gauge, PressAction, Progress, Switch,
    ToggleAction,
};
use nativeview_view::{For, Modifier, ModifierList, Show, View, component, table_fn, view};
use nativeview_widgets::WidgetFamily;
use nativeview_widgets_view::{
    use_widget_entry, widget_press_action_for_domain, widget_style, widget_style_modifier,
    widget_toggle_action_for_domain,
};

use crate::model::{DemoDomain, extend_focus, refresh_metrics, reset_todos, toggle_todo};

static CLOCK_ICON: LazyLock<SvgPicture> = LazyLock::new(|| svg_picture!("assets/clock.svg"));
static PULSE_ICON: LazyLock<SvgPicture> = LazyLock::new(|| svg_picture!("assets/pulse.svg"));

pub(crate) fn svg_icon_mod(picture: SvgPicture, tint: ColorRgba) -> impl Modifier {
    table_fn(move |tx, node| {
        let row = SvgValue {
            picture: Some(picture),
            tint: Some(tint.into()),
            mirror_directional: false,
        };
        row.write(tx, node);
    })
}

/// Interactive checklist widget (`kind = "todos"`).
#[component]
pub fn TodosWidget() -> impl View {
    let entry = use_widget_entry();
    let domain =
        Memo::new(move || entry.with(|snap| snap.decode_state::<DemoDomain>().unwrap_or_default()));
    let compact = Memo::new(move || {
        entry.with(|snap| {
            matches!(
                snap.family,
                WidgetFamily::SystemSmall | WidgetFamily::AccessoryRectangular
            )
        })
    });

    let reset_btn = Show::new(
        move || !compact.get(),
        move || {
            view! {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    action: PressAction::from_modifier(move ||
                        widget_press_action_for_domain::<DemoDomain>(reset_todos()),
                    ),
                ) {
                    Text("Reset All")
                }
            }
        },
    );

    let todo_rows = For::new(
        move || {
            let max_items = if compact.get() { 2 } else { 3 };
            domain.with(|d| d.todos.iter().take(max_items).cloned().collect::<Vec<_>>())
        },
        |item| item.id,
        move |item| {
            let id = item.peek().id;
            view! {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .width_pct(100.0),
                ) {
                    Switch(
                        checked: move || item.with(|t| t.done),
                        label: move || Some(item.with(|t| t.title.clone())),
                        action: ToggleAction::from_modifier(move ||
                            widget_toggle_action_for_domain::<DemoDomain>(toggle_todo(id)),
                        ),
                    )
                }
            }
        },
    );

    view! {
        Card(
            with: ModifierList::new().with(widget_style_modifier(
                widget_style().container_relative_shape().into_value(),
            )),
            nv_style: move || {
                TypedStyle::new()
                    .flex_col()
                    .gap(if compact.get() { 6.0 } else { 4.0 })
                    .padding(10.0)
                    .width_pct(100.0)
                    .height_pct(100.0)
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(6.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                ) {
                    Text(
                        "NV Tasks",
                        with: widget_style().accentable(),
                        style: TypedStyle::new().font_size(14.0).font_weight(700),
                    )
                    Text(
                        move || {
                            domain.with(|d| {
                                let done = d.todos.iter().filter(|t| t.done).count();
                                format!("{done}/{}", d.todos.len())
                            })
                        },
                        style: TypedStyle::new().font_size(12.0),
                    )
                }
                {reset_btn}
            }
            Progress(
                value: move || {
                    domain.with(|d| {
                        let total = d.todos.len().max(1) as f32;
                        let done = d.todos.iter().filter(|t| t.done).count() as f32;
                        done / total
                    })
                },
                total: 1.0,
                accessibility_label: "Task completion",
                with: ModifierList::new().with(widget_style().accentable()),
            )
            Node(
                with: widget_style().privacy_sensitive(),
                style: TypedStyle::new().flex_col().gap(4.0).width_pct(100.0),
            ) {
                {todo_rows}
            }
        }
    }
}

/// Live countdown timer widget (`kind = "focus"`).
#[component]
pub fn FocusWidget() -> impl View {
    let entry = use_widget_entry();
    let domain =
        Memo::new(move || entry.with(|snap| snap.decode_state::<DemoDomain>().unwrap_or_default()));
    let accent = ColorRgba::rgba(59, 130, 246, 255);

    view! {
        Card(
            with: ModifierList::new().with(widget_style().container_relative_shape()),
            nv_style: TypedStyle::new()
                .flex_col()
                .gap(8.0)
                .padding(12.0)
                .width_pct(100.0)
                .height_pct(100.0),
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(6.0),
            ) {
                Node(
                    with: (
                        svg_icon_mod(CLOCK_ICON.clone(), accent),
                        widget_style().accentable(),
                    ),
                    style: TypedStyle::new().width_px(18.0).height_px(18.0),
                )
                Text(
                    "Deep Focus",
                    with: widget_style().accentable(),
                    style: TypedStyle::new().font_size(14.0).font_weight(700),
                )
            }
            DateText(
                start_epoch_s: move || domain.with(|d| d.focus_start_s),
                target_epoch_s: move || domain.with(|d| d.focus_end_s),
                mode: DateTextMode::BoundedCountdown,
                fallback: move || {
                    let end_s = domain.with(|d| d.focus_end_s);
                    let now_s = entry.with(|s| s.effective_epoch_s);
                    let remaining_m = ((end_s - now_s).max(0) + 59) / 60;
                    Some(format!("{remaining_m}m left"))
                },
                nv_style: TypedStyle::new().font_size(22.0).font_weight(700),
            )
            Progress(
                counts_down: true,
                timer_start_s: move || domain.with(|d| d.focus_start_s),
                timer_end_s: move || domain.with(|d| d.focus_end_s),
                tint: accent,
                accessibility_label: "Focus timer",
                with: ModifierList::new().with(widget_style().accentable()),
            )
            Button(
                variant: ButtonVariant::Primary,
                size: ButtonSize::Sm,
                action: PressAction::from_modifier(move ||
                    widget_press_action_for_domain::<DemoDomain>(extend_focus(5 * 60)),
                ),
            ) {
                Text("+5 min")
            }
        }
    }
}

/// System status dashboard widget (`kind = "status"`).
#[component]
pub fn StatusWidget() -> impl View {
    let entry = use_widget_entry();
    let domain =
        Memo::new(move || entry.with(|snap| snap.decode_state::<DemoDomain>().unwrap_or_default()));
    let compact = Memo::new(move || {
        entry.with(|snap| {
            matches!(
                snap.family,
                WidgetFamily::SystemSmall | WidgetFamily::AccessoryRectangular
            )
        })
    });
    let accent = ColorRgba::rgba(16, 185, 129, 255);

    let sample_btn = Show::new(
        move || !compact.get(),
        move || {
            view! {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    action: PressAction::from_modifier(move ||
                        widget_press_action_for_domain::<DemoDomain>(refresh_metrics()),
                    ),
                ) {
                    Text("Sample")
                }
            }
        },
    );

    view! {
        Card(
            with: ModifierList::new().with(widget_style().container_relative_shape()),
            nv_style: TypedStyle::new()
                .flex_col()
                .gap(8.0)
                .padding(12.0)
                .width_pct(100.0)
                .height_pct(100.0),
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(6.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(4.0),
                ) {
                    Node(
                        with: (
                            svg_icon_mod(PULSE_ICON.clone(), accent),
                            widget_style().accentable(),
                        ),
                        style: TypedStyle::new().width_px(16.0).height_px(16.0),
                    )
                    Text(
                        move || if compact.get() { "Status" } else { "NV Status" },
                        with: widget_style().accentable(),
                        style: TypedStyle::new().font_size(13.0).font_weight(700),
                    )
                }
                {sample_btn}
            }
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceAround)
                    .gap(10.0),
            ) {
                Gauge(
                    value: move || f32::from(domain.with(|d| d.cpu_pct.min(100))) / 100.0,
                    min: 0.0,
                    max: 1.0,
                    style: GaugeStyle::CircularCapacity,
                    label: "CPU",
                    value_text: move || format!("{}%", domain.with(|d| d.cpu_pct)),
                    tint: accent,
                    with: ModifierList::new().with(widget_style().accentable()),
                )
                Gauge(
                    value: move || f32::from(domain.with(|d| d.battery_pct.min(100))) / 100.0,
                    min: 0.0,
                    max: 1.0,
                    style: GaugeStyle::CircularCapacity,
                    label: "Battery",
                    value_text: move || format!("{}%", domain.with(|d| d.battery_pct)),
                    with: ModifierList::new().with(widget_style().accentable()),
                )
            }
        }
    }
}
