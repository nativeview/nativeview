//! Interactive playgrounds for `progress` and `gauge`.

use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Gauge, GaugeStyle, NativeProgress,
    NativeSlider, Orientation, use_theme,
};
use nativeview_view::{AnyView, View, component, view};

use super::{card_style, demo_root, header_row_style, row_wrap_style};

// ---------------------------------------------------------------------------
// 12. module-progress
// ---------------------------------------------------------------------------

pub const MODULE_PROGRESS_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::{NativeProgress, NativeSlider};
use nativeview_view::{component, view, View};

#[component]
pub fn ProgressDemo() -> impl View {
    let pct = LocalSignal::new(62.0_f64);
    let indeterminate = LocalSignal::new(false);

    view! {
        NativeProgress(
            value: move || pct.get() as f32,
            total: 100.0,
            indeterminate: indeterminate,
            accessibility_label: "Upload progress",
        )
        NativeSlider(value: pct, min: 0.0, max: 100.0, step: 2.0, on_change: move |v| pct.set(v))
    }
}"#;

#[component]
pub fn ModuleProgressDemo() -> impl View {
    let pct = LocalSignal::new(62.0_f64);
    let indeterminate = LocalSignal::new(false);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-progress-readout",
                label: move || {
                    if indeterminate.get() {
                        "Mode: Indeterminate".to_owned()
                    } else {
                        format!("Progress: {}%", pct.get().round() as i64)
                    }
                },
                variant: BadgeVariant::Accent,
            )
            Button(
                test_id: "pg-mod-progress-mode",
                variant: move || if indeterminate.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                size: ButtonSize::Sm,
                on_press: move |()| indeterminate.set(!indeterminate.peek()),
            ) {
                Text(move || if indeterminate.get() { "Indeterminate: On" } else { "Indeterminate: Off" })
            }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            NativeProgress(
                test_id: "pg-mod-progress-bar",
                value: move || pct.get() as f32,
                total: 100.0,
                indeterminate: indeterminate,
                accessibility_label: "Task progress",
            )
            NativeSlider(
                test_id: "pg-mod-progress-slider",
                value: pct,
                min: 0.0,
                max: 100.0,
                step: 2.0,
                orientation: Orientation::Horizontal,
                disabled: indeterminate,
                label: "Adjust progress",
                on_change: move |v: f64| pct.set(v),
                nv_style: TypedStyle::new().width_pct(100.0),
            )
        }
    });

    demo_root("pg-mod-progress-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 13. module-gauge
// ---------------------------------------------------------------------------

pub const MODULE_GAUGE_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::{Gauge, GaugeStyle, NativeSlider};
use nativeview_view::{component, view, View};

#[component]
pub fn GaugeDemo() -> impl View {
    let load = LocalSignal::new(72.0_f64);

    view! {
        Gauge(
            value: move || load.get() as f32,
            min: 0.0,
            max: 100.0,
            style: GaugeStyle::CircularCapacity,
            label: "CPU",
            value_text: move || format!("{}%", load.get().round() as i64),
        )
        NativeSlider(value: load, min: 0.0, max: 100.0, step: 1.0, on_change: move |v| load.set(v))
    }
}"#;

#[component]
pub fn ModuleGaugeDemo() -> impl View {
    let value = LocalSignal::new(72.0_f64);
    let style_kind = LocalSignal::new(GaugeStyle::CircularCapacity);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-gauge-readout",
                label: move || format!("Load: {}%", value.get().round() as i64),
                variant: move || {
                    let v = value.get();
                    if v >= 85.0 {
                        BadgeVariant::Danger
                    } else if v >= 65.0 {
                        BadgeVariant::Warning
                    } else {
                        BadgeVariant::Success
                    }
                },
            )
            Node(style: TypedStyle::row().gap(6.0)) {
                Button(
                    test_id: "pg-mod-gauge-circular",
                    variant: move || if style_kind.get() == GaugeStyle::CircularCapacity { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| style_kind.set(GaugeStyle::CircularCapacity),
                ) { Text("Circular") }
                Button(
                    test_id: "pg-mod-gauge-linear",
                    variant: move || if style_kind.get() == GaugeStyle::LinearCapacity { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| style_kind.set(GaugeStyle::LinearCapacity),
                ) { Text("Linear") }
            }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            Node(style: row_wrap_style()) {
                Gauge(
                    test_id: "pg-mod-gauge-view",
                    value: move || value.get() as f32,
                    min: 0.0,
                    max: 100.0,
                    style: style_kind,
                    label: "CPU",
                    value_text: move || format!("{}%", value.get().round() as i64),
                    tint: move || {
                        let theme = use_theme();
                        let v = value.get();
                        if v >= 85.0 {
                            Some(theme.status.danger.text)
                        } else if v >= 65.0 {
                            Some(theme.status.warning.text)
                        } else {
                            Some(theme.status.success.text)
                        }
                    },
                )
            }
            NativeSlider(
                test_id: "pg-mod-gauge-slider",
                value: value,
                min: 0.0,
                max: 100.0,
                step: 1.0,
                orientation: Orientation::Horizontal,
                label: "Gauge value",
                on_change: move |v: f64| value.set(v),
                nv_style: TypedStyle::new().width_pct(100.0),
            )
        }
    });

    demo_root("pg-mod-gauge-root", vec![header, body])
}
