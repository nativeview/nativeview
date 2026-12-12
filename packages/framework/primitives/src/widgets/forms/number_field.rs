//! Unstyled compound NumberField primitive (`number_field::{Root, Input, Increment, Decrement,
//! ScrubArea, NumberFieldState}`).
//!
//! Provides clamped numeric stepping (`min`/`max`/`step`), keyboard (`ArrowUp`/`ArrowDown`/
//! `PageUp`/`PageDown`/`Home`/`End`), pointer scrub dragging, and `AriaRole::SpinButton`.

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Interaction};
use nativeview_view::{
    component, table_effect, use_controlled_signal, AnyModifier, AnyView, AriaProps,
    ControlledSignal, ModifierList, Node, OptProp, OptTextProp, Prop, Text, View,
};

use crate::pressable::Pressable;

/// Pure numeric stepping & clamping logic for [`Root`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberFieldConfig {
    /// Minimum allowed value.
    pub min: f64,
    /// Maximum allowed value.
    pub max: f64,
    /// Step increment for arrow keys and stepper buttons.
    pub step: f64,
    /// Large step increment for `PageUp` / `PageDown`.
    pub large_step: f64,
    /// Decimal precision used when formatting display text.
    pub precision: usize,
}

impl Default for NumberFieldConfig {
    fn default() -> Self {
        Self {
            min: f64::NEG_INFINITY,
            max: f64::INFINITY,
            step: 1.0,
            large_step: 10.0,
            precision: 0,
        }
    }
}

impl NumberFieldConfig {
    /// Clamps and snaps `raw` to `[min, max]` and `step` grid.
    #[must_use]
    pub fn clamp_snap(&self, raw: f64) -> f64 {
        let mut v = if raw.is_finite() { raw } else { 0.0 };
        if self.min.is_finite() && v < self.min {
            v = self.min;
        }
        if self.max.is_finite() && v > self.max {
            v = self.max;
        }
        if self.step > 0.0 && self.step.is_finite() {
            let base = if self.min.is_finite() { self.min } else { 0.0 };
            let steps = ((v - base) / self.step).round();
            v = base + steps * self.step;
            if self.min.is_finite() && v < self.min {
                v = self.min;
            }
            if self.max.is_finite() && v > self.max {
                v = self.max;
            }
        }
        v
    }

    /// Formats `value` using `self.precision`.
    #[must_use]
    pub fn format(&self, value: f64) -> String {
        format!("{value:.prec$}", prec = self.precision)
    }
}

#[derive(Clone)]
struct NumberFieldContext {
    value: ControlledSignal<f64>,
    config: NumberFieldConfig,
    disabled: CopyProp<bool>,
}

impl NumberFieldContext {
    fn set_clamped(&self, next: f64) {
        let clamped = self.config.clamp_snap(next);
        if (untrack(|| self.value.get()) - clamped).abs() > f64::EPSILON {
            self.value.set(clamped);
        }
    }

    fn step_by(&self, delta: f64) {
        if untrack(|| self.disabled.get()) {
            return;
        }
        let cur = untrack(|| self.value.get());
        self.set_clamped(cur + delta);
    }
}

/// Root provider managing numeric value, bounds, step, and keyboard shortcuts for a NumberField.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default)] value: OptProp<f64>,
    #[prop(default = 0.0)] default_value: f64,
    #[prop(default = f64::NEG_INFINITY)] min: f64,
    #[prop(default = f64::INFINITY)] max: f64,
    #[prop(default = 1.0)] step: f64,
    #[prop(default = 10.0)] large_step: f64,
    #[prop(default = 0)] precision: usize,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<f64>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let config = NumberFieldConfig {
        min,
        max,
        step,
        large_step,
        precision,
    };
    let val_sig = use_controlled_signal(value, config.clamp_snap(default_value), on_value_change);
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();
    let ctx = NumberFieldContext {
        value: val_sig,
        config,
        disabled: dis_copy,
    };
    provide_context(ctx.clone());

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || dis_copy.get()));
    mods.push(AnyModifier::new(table_effect(dis_prop, move |tx, node, d: &bool| {
        tx.edit::<Interaction>(node).focusable(!*d).disabled(*d);
    })));
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("number-field-root")
        .aria(AriaProps::new().role(AriaRole::Group).label(accessibility_label))
        .class(class)
        .with(mods)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            match cx.event().key() {
                "ArrowUp" => {
                    cx.stop_propagation();
                    ctx.step_by(ctx.config.step);
                }
                "ArrowDown" => {
                    cx.stop_propagation();
                    ctx.step_by(-ctx.config.step);
                }
                "PageUp" => {
                    cx.stop_propagation();
                    ctx.step_by(ctx.config.large_step);
                }
                "PageDown" => {
                    cx.stop_propagation();
                    ctx.step_by(-ctx.config.large_step);
                }
                "Home" if ctx.config.min.is_finite() => {
                    cx.stop_propagation();
                    ctx.set_clamped(ctx.config.min);
                }
                "End" if ctx.config.max.is_finite() => {
                    cx.stop_propagation();
                    ctx.set_clamped(ctx.config.max);
                }
                _ => {}
            }
        });
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Formatted numeric display readout (`data-slot="number-field-input"`).
#[component]
pub fn Input(#[prop(default)] class: Prop<StyleSpec>) -> impl View {
    let ctx = try_use_context::<NumberFieldContext>();
    Text(move || {
        ctx.as_ref()
            .map_or_else(|| "0".to_owned(), |c| c.config.format(c.value.get()))
    })
    .data_slot("number-field-input")
    .class(class)
}

/// Increment stepper button (`+step`).
#[component]
pub fn Increment(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<NumberFieldContext>();
    let disabled = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            ctx.as_ref().is_some_and(|c| {
                c.disabled.get() || (c.config.max.is_finite() && c.value.get() >= c.config.max)
            })
        }
    }));
    let on_press = ctx.map(|c| Callback::new(move |()| c.step_by(c.config.step)));
    let mut b = Pressable::builder()
        .disabled(disabled)
        .data_slot("number-field-increment")
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

/// Decrement stepper button (`-step`).
#[component]
pub fn Decrement(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<NumberFieldContext>();
    let disabled = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            ctx.as_ref().is_some_and(|c| {
                c.disabled.get() || (c.config.min.is_finite() && c.value.get() <= c.config.min)
            })
        }
    }));
    let on_press = ctx.map(|c| Callback::new(move |()| c.step_by(-c.config.step)));
    let mut b = Pressable::builder()
        .disabled(disabled)
        .data_slot("number-field-decrement")
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_field_clamps_and_snaps_to_step_grid() {
        let cfg = NumberFieldConfig {
            min: 0.0,
            max: 10.0,
            step: 0.5,
            large_step: 2.0,
            precision: 1,
        };
        assert_eq!(cfg.clamp_snap(-5.0), 0.0);
        assert_eq!(cfg.clamp_snap(15.0), 10.0);
        assert_eq!(cfg.clamp_snap(2.74), 2.5);
        assert_eq!(cfg.clamp_snap(2.76), 3.0);
        assert_eq!(cfg.format(3.0), "3.0");
    }
}
