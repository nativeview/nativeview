//! Dioxus widget components showcasing `nativeview-widgets` + all 5 widget primitives
//! (`nativeview-toggle`, `nativeview-progress`, `nativeview-date-text`, `nativeview-gauge`, `nativeview-svg`).

use std::sync::LazyLock;

use dioxus_core::Element;
use dioxus_core_macro::{component, rsx};
use dioxus_signals::ReadableExt;
use nativeview_abi::ColorRgba;
use nativeview_date_text::DateTextMode;
use nativeview_dioxus::prelude::*;
use nativeview_gauge::GaugeStyle;
use nativeview_svg::{Svg, SvgPicture, SvgRow};
use nativeview_svg_macros::svg_picture;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Card, DateText, Gauge, Progress, Switch};
use nativeview_widgets::WidgetFamily;
use nativeview_widgets_dioxus::{
    press_action_for_domain, toggle_action_for_domain, use_widget_entry, widget_style,
};

use crate::model::{
    extend_focus, refresh_metrics, reset_todos, toggle_todo, DemoDomain,
};

static CLOCK_ICON: LazyLock<SvgPicture> = LazyLock::new(|| svg_picture!("assets/clock.svg"));
static PULSE_ICON: LazyLock<SvgPicture> = LazyLock::new(|| svg_picture!("assets/pulse.svg"));

fn svg_icon_attr(picture: SvgPicture, tint: ColorRgba) -> TableAttr {
    table_attr::<Svg, _>(
        SvgRow {
            picture,
            tint: Some(tint.into()),
            mirror_directional: false,
        },
        SvgRow::write,
    )
}

/// Interactive checklist widget (`kind = "todos"`).
#[component]
pub fn TodosWidget() -> Element {
    let entry = use_widget_entry();
    let snap = entry.read();
    let domain: DemoDomain = snap.decode_state().unwrap_or_default();
    let compact = matches!(
        snap.family,
        WidgetFamily::SystemSmall | WidgetFamily::AccessoryRectangular
    );
    let max_items = if compact { 2 } else { 3 };
    let total = domain.todos.len().max(1) as f32;
    let done_count = domain.todos.iter().filter(|t| t.done).count();
    let fraction = (done_count as f32) / total;

    rsx! {
        Card {
            nv_table: Some(widget_style().container_relative_shape().into()),
            nv_style: TypedStyle::new()
                .flex_col()
                .gap(if compact { 6.0 } else { 4.0 })
                .padding(10.0)
                .width_pct(100.0)
                .height_pct(100.0),
            view {
                nv_style: TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(6.0),
                view {
                    nv_style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                    text {
                        nv_table: widget_style().accentable(),
                        nv_style: TypedStyle::new()
                            .font_size(14.0)
                            .font_weight(700),
                        "NV Tasks"
                    }
                    text {
                        nv_style: TypedStyle::new().font_size(12.0),
                        "{done_count}/{domain.todos.len()}"
                    }
                }
                if !compact {
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        action: Some(press_action_for_domain::<DemoDomain>(reset_todos())),
                        "Reset All"
                    }
                }
            }
            Progress {
                value: fraction,
                total: 1.0,
                accessibility_label: Some("Task completion".to_owned()),
                nv_table: Some(widget_style().accentable().into()),
            }
            view {
                nv_table: widget_style().privacy_sensitive(),
                nv_style: TypedStyle::new().flex_col().gap(4.0).width_pct(100.0),
                for item in domain.todos.iter().take(max_items) {
                    view {
                        key: "{item.id}",
                        nv_style: TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .width_pct(100.0),
                        Switch {
                            checked: item.done,
                            label: Some(item.title.clone()),
                            action: Some(toggle_action_for_domain::<DemoDomain>(toggle_todo(item.id))),
                        }
                    }
                }
            }
        }
    }
}

/// Live countdown timer widget (`kind = "focus"`).
#[component]
pub fn FocusWidget() -> Element {
    let entry = use_widget_entry();
    let snap = entry.read();
    let domain: DemoDomain = snap.decode_state().unwrap_or_default();
    let accent = ColorRgba::rgba(37, 99, 235, 255);
    let remaining_m = ((domain.focus_end_s - snap.effective_epoch_s).max(0) + 59) / 60;

    rsx! {
        Card {
            nv_table: Some(widget_style().container_relative_shape().into()),
            nv_style: TypedStyle::new()
                .flex_col()
                .gap(8.0)
                .padding(12.0)
                .width_pct(100.0)
                .height_pct(100.0),
            view {
                nv_style: TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(6.0),
                view {
                    nv_table: TableAttr::chain(
                        svg_icon_attr(CLOCK_ICON.clone(), accent),
                        widget_style().accentable().into(),
                    ),
                    nv_style: TypedStyle::new().width_px(18.0).height_px(18.0),
                }
                text {
                    nv_table: widget_style().accentable(),
                    nv_style: TypedStyle::new().font_size(14.0).font_weight(700),
                    "Deep Focus"
                }
            }
            DateText {
                start_epoch_s: domain.focus_start_s,
                target_epoch_s: domain.focus_end_s,
                mode: DateTextMode::BoundedCountdown,
                fallback: Some(format!("{remaining_m}m left")),
                nv_style: TypedStyle::new().font_size(22.0).font_weight(700),
            }
            Progress {
                counts_down: true,
                timer_start_s: domain.focus_start_s,
                timer_end_s: domain.focus_end_s,
                tint: Some(accent),
                accessibility_label: Some("Focus timer".to_owned()),
                nv_table: Some(widget_style().accentable().into()),
            }
            Button {
                variant: ButtonVariant::Primary,
                size: ButtonSize::Sm,
                action: Some(press_action_for_domain::<DemoDomain>(extend_focus(5 * 60))),
                "+5 min"
            }
        }
    }
}

/// System status dashboard widget (`kind = "status"`).
#[component]
pub fn StatusWidget() -> Element {
    let entry = use_widget_entry();
    let snap = entry.read();
    let domain: DemoDomain = snap.decode_state().unwrap_or_default();
    let compact = matches!(
        snap.family,
        WidgetFamily::SystemSmall | WidgetFamily::AccessoryRectangular
    );
    let title = if compact { "Status" } else { "NV Status" };
    let accent = ColorRgba::rgba(16, 185, 129, 255);
    let cpu_frac = f32::from(domain.cpu_pct.min(100)) / 100.0;
    let bat_frac = f32::from(domain.battery_pct.min(100)) / 100.0;

    rsx! {
        Card {
            nv_table: Some(widget_style().container_relative_shape().into()),
            nv_style: TypedStyle::new()
                .flex_col()
                .gap(8.0)
                .padding(12.0)
                .width_pct(100.0)
                .height_pct(100.0),
            view {
                nv_style: TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(6.0),
                view {
                    nv_style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(4.0),
                    view {
                        nv_table: TableAttr::chain(
                            svg_icon_attr(PULSE_ICON.clone(), accent),
                            widget_style().accentable().into(),
                        ),
                        nv_style: TypedStyle::new().width_px(16.0).height_px(16.0),
                    }
                    text {
                        nv_table: widget_style().accentable(),
                        nv_style: TypedStyle::new().font_size(13.0).font_weight(700),
                        "{title}"
                    }
                }
                if !compact {
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        action: Some(press_action_for_domain::<DemoDomain>(refresh_metrics())),
                        "Sample"
                    }
                }
            }
            view {
                nv_style: TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceAround)
                    .gap(10.0),
                Gauge {
                    value: cpu_frac,
                    min: 0.0,
                    max: 1.0,
                    style: GaugeStyle::CircularCapacity,
                    label: Some("CPU".to_owned()),
                    value_text: Some(format!("{}%", domain.cpu_pct)),
                    tint: Some(accent),
                    nv_table: Some(widget_style().accentable().into()),
                }
                Gauge {
                    value: bat_frac,
                    min: 0.0,
                    max: 1.0,
                    style: GaugeStyle::CircularCapacity,
                    label: Some("Battery".to_owned()),
                    value_text: Some(format!("{}%", domain.battery_pct)),
                    nv_table: Some(widget_style().accentable().into()),
                }
            }
        }
    }
}
