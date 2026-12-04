//! Themed cross-platform indicator & live-time display primitives: [`Gauge`], [`Progress`], and
//! [`DateText`].

use std::borrow::Cow;

use nativeview_abi::ColorRgba;
pub use nativeview_date_text::DateTextMode;
use nativeview_date_text::DateTextRow;
use nativeview_gauge::GaugeRow;
pub use nativeview_gauge::GaugeStyle;
use nativeview_progress::ProgressRow;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, TextAlign};
use nativeview_view::{
    component, table_effect, AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, View,
};

use crate::surface::{SurfaceStyleExt, TypedTextStyle};
use crate::theme::use_theme;

/// Bounded gauge displaying `value` within `[min, max]` as a circular ring or linear bar
/// (`nv.gauge`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Gauge(
    value: Prop<f32>,
    #[prop(default = 0.0)] min: Prop<f32>,
    #[prop(default = 1.0)] max: Prop<f32>,
    #[prop(default)] style: Prop<GaugeStyle>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] value_text: OptTextProp,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let value_copy = value.into_copy();
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let style_copy = style.into_copy();
    let label_copy = label.into_copy();
    let value_text_copy = value_text.into_copy();
    let tint_copy = tint.into_copy();
    let nv_style = nv_style.into_copy();

    let row_prop = Prop::Derived(Box::new(move || GaugeRow {
        value: value_copy.get(),
        min: min_copy.get(),
        max: max_copy.get(),
        style: style_copy.get(),
        label: label_copy.get().map(Cow::into_owned).unwrap_or_default(),
        value_text: value_text_copy
            .get()
            .map(Cow::into_owned)
            .unwrap_or_default(),
        tint: tint_copy.get().map(Rgba::from),
    }));

    LeafNode::new()
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Meter)
                .label(OptTextProp::Derived(Box::new(move || label_copy.get()))),
        )
        .with(table_effect(row_prop, |tx, n, row| {
            GaugeRow::write(tx, n, row);
        }))
        .style(move || {
            let theme = use_theme();
            let base = if style_copy.get().is_circular() {
                let dim = theme.scaled_control_px(44.0);
                TypedStyle::new()
                    .min_width_px(dim)
                    .min_height_px(dim)
                    .flex_shrink(0.0)
                    .color(theme.text.primary)
            } else {
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(theme.scaled_control_px(12.0))
                    .color(theme.text.primary)
            };
            base.merge_opt(nv_style.get().as_ref())
        })
        .with(with)
}

/// Determinate, indeterminate, or timer-interval progress indicator (`nv.progress`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Progress(
    #[prop(default = 0.0)] value: Prop<f32>,
    #[prop(default = 1.0)] total: Prop<f32>,
    #[prop(default = false)] indeterminate: Prop<bool>,
    #[prop(default = false)] counts_down: Prop<bool>,
    #[prop(default = 0)] timer_start_s: Prop<i64>,
    #[prop(default = 0)] timer_end_s: Prop<i64>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let value_copy = value.into_copy();
    let total_copy = total.into_copy();
    let indeterminate_copy = indeterminate.into_copy();
    let counts_down_copy = counts_down.into_copy();
    let start_copy = timer_start_s.into_copy();
    let end_copy = timer_end_s.into_copy();
    let tint_copy = tint.into_copy();
    let nv_style = nv_style.into_copy();

    let row_prop = Prop::Derived(Box::new(move || ProgressRow {
        value: value_copy.get(),
        total: total_copy.get(),
        indeterminate: indeterminate_copy.get(),
        counts_down: counts_down_copy.get(),
        timer_start_s: start_copy.get(),
        timer_end_s: end_copy.get(),
        tint: tint_copy.get().map(Rgba::from),
    }));

    LeafNode::new()
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::ProgressBar)
                .label(accessibility_label),
        )
        .with(table_effect(row_prop, |tx, n, row| {
            ProgressRow::write(tx, n, row);
        }))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(theme.scaled_control_px(8.0))
                .radius(theme.radius.full)
                .merge_opt(nv_style.get().as_ref())
        })
        .with(with)
}

/// Live OS-native timer, bounded countdown, relative duration, or wall-clock date/time text
/// (`nv.date_text`).
#[component]
pub fn DateText(
    #[prop(default = 0)] start_epoch_s: Prop<i64>,
    #[prop(default = 0)] target_epoch_s: Prop<i64>,
    #[prop(default)] mode: Prop<DateTextMode>,
    #[prop(default)] fallback: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let start_copy = start_epoch_s.into_copy();
    let target_copy = target_epoch_s.into_copy();
    let mode_copy = mode.into_copy();
    let fallback_copy = fallback.into_copy();
    let nv_style = nv_style.into_copy();

    let row_prop = Prop::Derived(Box::new(move || DateTextRow {
        start_epoch_s: start_copy.get(),
        target_epoch_s: target_copy.get(),
        mode: mode_copy.get(),
        fallback: fallback_copy.get().map(Cow::into_owned).unwrap_or_default(),
    }));

    LeafNode::new()
        .test_id(test_id)
        .with(table_effect(row_prop, |tx, n, row| {
            DateTextRow::write(tx, n, row);
        }))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .min_width_px(0.0)
                .line_height_ratio(theme.typography.body.line_height)
                .text_style(TypedTextStyle {
                    color: theme.text.primary,
                    font_size: theme.typography.body.size,
                    font_weight: 400,
                    text_align: TextAlign::Left,
                    opacity: 1.0,
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .with(with)
}
