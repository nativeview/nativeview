//! Adaptive [`Stepper`]: renders [`NativeStepper`] on native OS hosts under
//! [`PresentationPolicy::ADAPTIVE`] / [`PresentationPolicy::NATIVE`] (when the `stepper` feature
//! is enabled), and a theme-styled accessible `−` / `+` stepper group on Web, Skia, Headless, or
//! [`PresentationPolicy::CUSTOM`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::{untrack, Callback};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, CursorKind};
use nativeview_tables::LayoutDirection;
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, View,
};

use crate::components::interactive::{use_instance_id, InteractionProps};
#[cfg(feature = "stepper")]
use crate::components::native_stepper::NativeStepper;
use crate::presentation::{
    use_presentation_mode, PresentationCaps, PresentationMode, PresentationPolicy,
};
use crate::theme::use_theme;

fn step_value(cur: f64, min: f64, max: f64, step: f64, wraps: bool, delta: f64) -> f64 {
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    let st = if step.is_finite() && step > 0.0 {
        step
    } else {
        1.0
    };
    let next = cur + delta * st;
    if wraps {
        if next > hi {
            lo
        } else if next < lo {
            hi
        } else {
            next
        }
    } else {
        next.clamp(lo, hi)
    }
}

/// Adaptive numeric stepper control (`−` / `+`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Stepper(
    #[prop(default = 0.0)] value: Prop<f64>,
    #[prop(default = 0.0)] min: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default = 1.0)] step: Prop<f64>,
    #[prop(default = false)] wraps: Prop<bool>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_commit: Option<Callback<f64>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    #[cfg(feature = "stepper")]
    if untrack(|| use_presentation_mode(presentation.get(), PresentationCaps::ALL))
        == PresentationMode::Native
    {
        let mut native = NativeStepper::builder()
            .value(value)
            .min(min)
            .max(max)
            .step(step)
            .wraps(wraps)
            .direction(direction)
            .disabled(disabled)
            .label(label)
            .tint(tint)
            .focusable(focusable)
            .tab_index(tab_index)
            .id(id)
            .accessibility_label(accessibility_label)
            .aria_describedby(aria_describedby)
            .test_id(test_id)
            .nv_style(nv_style)
            .with(with);
        if let Some(n) = name {
            native = native.name(n);
        }
        if let Some(cb) = on_change {
            native = native.on_change(cb);
        }
        if let Some(cb) = on_commit {
            native = native.on_commit(cb);
        }
        return AnyView::new(native.build());
    }

    #[cfg(not(feature = "stepper"))]
    let _ = presentation;
    let _ = (direction, tint, focusable, tab_index, name);

    let value_copy = value.into_copy();
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let wraps_copy = wraps.into_copy();
    let disabled_copy = disabled.into_copy();
    let label_copy = label.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-stepper", tid_init.as_deref());
    let dec_tid = format!("{base_id}-decrement");
    let inc_tid = format!("{base_id}-increment");

    let emit = move |delta: f64| {
        if untrack(|| disabled_copy.get()) {
            return;
        }
        let next = untrack(|| {
            step_value(
                value_copy.get(),
                min_copy.get(),
                max_copy.get(),
                step_copy.get(),
                wraps_copy.get(),
                delta,
            )
        });
        if next != untrack(|| value_copy.get()) {
            if let Some(cb) = on_change {
                let _ = cb.try_call(next);
            }
            if let Some(cb) = on_commit {
                let _ = cb.try_call(next);
            }
        }
    };

    let btn_style = move || {
        let theme = use_theme();
        let dis = disabled_copy.get();
        TypedStyle::new()
            .flex_row()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::Center)
            .min_width_px(theme.scaled_control_px(28.0))
            .min_height_px(theme.scaled_control_px(28.0))
            .radius(theme.radius.sm)
            .bg(theme.surface.raised)
            .border(1.0, theme.border.default)
            .cursor(if dis {
                CursorKind::Default
            } else {
                CursorKind::Pointer
            })
            .opacity(if dis { 0.5 } else { 1.0 })
    };

    let dec_btn = Node::new()
        .test_id(dec_tid)
        .data_slot("stepper-decrement")
        .aria(AriaProps::new().role(AriaRole::Button).label("Decrement"))
        .with(InteractionProps::new().disabled(disabled_copy).focusable(true))
        .style(btn_style)
        .on_press(move |_| emit(-1.0))
        .child(Text("\u{2212}"));

    let inc_btn = Node::new()
        .test_id(inc_tid)
        .data_slot("stepper-increment")
        .aria(AriaProps::new().role(AriaRole::Button).label("Increment"))
        .with(InteractionProps::new().disabled(disabled_copy).focusable(true))
        .style(btn_style)
        .on_press(move |_| emit(1.0))
        .child(Text("+"));

    AnyView::new(
        Node::new()
            .debug_id(id)
            .test_id(test_id)
            .data_slot("stepper")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Group)
                    .label(OptTextProp::Derived(Box::new(move || {
                        a11y_copy.get().or_else(|| label_copy.get())
                    })))
                    .described_by(aria_describedby),
            )
            .class(class_copy)
            .style(move || {
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(4.0)
                    .merge_opt(nv_style_copy.get().as_ref())
            })
            .with(with)
            .child(dec_btn)
            .child(inc_btn),
    )
}
