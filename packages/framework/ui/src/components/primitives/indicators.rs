//! Themed cross-platform indicator & live-time display primitives: `Gauge`, `Progress`, and
//! `DateText`.

#[cfg(any(feature = "gauge", feature = "date-text"))]
use std::borrow::Cow;

#[cfg(any(feature = "gauge", feature = "progress"))]
use nativeview_abi::ColorRgba;
#[cfg(feature = "date-text")]
pub use nativeview_date_text::DateTextMode;
#[cfg(feature = "date-text")]
use nativeview_date_text::DateTextValue;
#[cfg(feature = "gauge")]
use nativeview_gauge::GaugeValue;
#[cfg(feature = "gauge")]
pub use nativeview_gauge::GaugeStyle;
#[cfg(feature = "progress")]
pub use nativeview_progress::ProgressValue;
#[cfg(any(feature = "gauge", feature = "progress"))]
use nativeview_store::Rgba;
#[cfg(any(feature = "gauge", feature = "progress"))]
use nativeview_style::{SlotRecipe, StyleSpec};
#[cfg(any(feature = "gauge", feature = "progress", feature = "date-text"))]
use nativeview_style::TypedStyle;
#[cfg(any(feature = "gauge", feature = "progress"))]
use nativeview_tables::tables::AriaRole;
#[cfg(feature = "date-text")]
use nativeview_tables::tables::TextAlign;
#[cfg(any(feature = "gauge", feature = "progress"))]
use nativeview_view::AriaProps;
#[cfg(any(feature = "gauge", feature = "progress", feature = "date-text"))]
use nativeview_view::{
    component, table_value, LeafNode, ModifierList, OptProp, OptTextProp, Prop, View,
};

#[cfg(any(feature = "gauge", feature = "progress"))]
use crate::recipes::{merge_slot_and_class, try_use_recipe_theme};
#[cfg(feature = "gauge")]
use crate::recipes::{GaugeRecipe, GaugeRecipeProps, GaugeSlots};
#[cfg(feature = "progress")]
use crate::recipes::{ProgressRecipe, ProgressRecipeProps, ProgressSlots};
#[cfg(feature = "date-text")]
use crate::surface::{SurfaceStyleExt, TypedTextStyle};
#[cfg(feature = "date-text")]
use crate::theme::{cached_theme_style, ui_preset_key, use_theme};

/// Bounded gauge displaying `value` within `[min, max]` as a circular ring or linear bar
/// (`nv.gauge`).
#[cfg(feature = "gauge")]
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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: GaugeSlots,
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
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let GaugeSlots { root: slot_root } = slots;

    let row_prop = Prop::Derived(Box::new(move || GaugeValue {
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
        .data_slot("gauge")
        .aria(
            AriaProps::new()
                .role(AriaRole::Meter)
                .label(OptTextProp::Derived(Box::new(move || label_copy.get()))),
        )
        .with(table_value::<GaugeValue, _>(row_prop))
        .class(move || {
            let props = GaugeRecipeProps {
                circular: style_copy.get().is_circular(),
            };
            let resolved = match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_gauge(&props)),
                None => GaugeRecipe.resolve_slots(&props),
            };
            merge_slot_and_class(resolved.root, slot_root.clone(), class_copy.get())
        })
        .style_opt(nv_style)
        .with(with)
}

/// Determinate, indeterminate, or timer-interval progress indicator (`nv.progress`).
#[cfg(feature = "progress")]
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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ProgressSlots,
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
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ProgressSlots { root: slot_root } = slots;

    let row_prop = Prop::Derived(Box::new(move || ProgressValue {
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
        .data_slot("progress")
        .aria(
            AriaProps::new()
                .role(AriaRole::ProgressBar)
                .label(accessibility_label),
        )
        .with(table_value::<ProgressValue, _>(row_prop))
        .class(move || {
            let props = ProgressRecipeProps {
                indeterminate: indeterminate_copy.get(),
            };
            let resolved = match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_progress(&props)),
                None => ProgressRecipe.resolve_slots(&props),
            };
            merge_slot_and_class(resolved.root, slot_root.clone(), class_copy.get())
        })
        .style_opt(nv_style)
        .with(with)
}

/// Alias for [`Progress`], matching `NativeButton` and `NativeSwitch` naming.
#[cfg(feature = "progress")]
pub use Progress as NativeProgress;

/// Live OS-native timer, bounded countdown, relative duration, or wall-clock date/time text
/// (`nv.date_text`).
#[cfg(feature = "date-text")]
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

    let row_prop = Prop::Derived(Box::new(move || DateTextValue {
        start_epoch_s: start_copy.get(),
        target_epoch_s: target_copy.get(),
        mode: mode_copy.get(),
        fallback: fallback_copy.get().map(Cow::into_owned).unwrap_or_default(),
    }));

    LeafNode::new()
        .test_id(test_id)
        .with(table_value::<DateTextValue, _>(row_prop))
        .class(move || {
            let theme = use_theme();
            cached_theme_style(&theme, ui_preset_key("nv.ui.date_text", 0), |theme| {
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
            })
        })
        .style_opt(nv_style)
        .with(with)
}
