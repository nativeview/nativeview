//! Interactive playgrounds for `progress` and `gauge`.

use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_docs::{DemoPanel, DemoStat, demo_choice, demo_toggle};
use nativeview_ui::{Gauge, GaugeStyle, NativeProgress, NativeSlider, Orientation, use_theme};
use nativeview_view::{View, component, view};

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

    let body = view! {
        Node(style: TypedStyle::col().width_pct(100.0).gap(14.0)) {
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
    };

    DemoPanel::new("pg-mod-progress-root")
        .control(demo_toggle("pg-mod-progress-mode", "Indeterminate", indeterminate))
        .demo(body)
        .fill()
        .stat(DemoStat::new("pg-mod-progress-readout", "Progress", move || {
            if indeterminate.get() { "Indeterminate".to_owned() } else { format!("{}%", pct.get().round() as i64) }
        }))
        .build()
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

    let gauge = view! {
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
    };
    let slider = view! {
        NativeSlider(
            test_id: "pg-mod-gauge-slider",
            value: value,
            min: 0.0,
            max: 100.0,
            step: 1.0,
            orientation: Orientation::Horizontal,
            label: "Gauge value",
            on_change: move |v: f64| value.set(v),
            nv_style: TypedStyle::new().width_px(280.0).max_width_pct(100.0),
        )
    };

    DemoPanel::new("pg-mod-gauge-root")
        .control(demo_choice(
            "pg-mod-gauge-style",
            "Gauge style",
            &[(GaugeStyle::CircularCapacity, "circular", "Circular"), (GaugeStyle::LinearCapacity, "linear", "Linear")],
            move || style_kind.get(),
            move |v| style_kind.set(v),
        ))
        .demo(gauge)
        .demo(slider)
        .stat(DemoStat::new("pg-mod-gauge-readout", "Load", move || format!("{}%", value.get().round() as i64)))
        .build()
}
