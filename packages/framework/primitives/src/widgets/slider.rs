//! Unstyled compound Slider primitive (`slider::{Root, Track, Range, Thumb}`).

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaOrientation, AriaRole, Interaction};
use nativeview_view::{
    component, table_effect, use_controlled_signal, AnyModifier, AnyView, AriaProps,
    ControlledSignal, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::focus::Orientation;

#[derive(Clone)]
struct SliderContext {
    value: ControlledSignal<f64>,
    min: f64,
    max: f64,
    step: f64,
    disabled: CopyProp<bool>,
}

impl SliderContext {
    fn clamped(&self, raw: f64) -> f64 {
        let clamped = raw.clamp(self.min, self.max);
        if self.step > 0.0 {
            let steps = ((clamped - self.min) / self.step).round();
            (self.min + steps * self.step).clamp(self.min, self.max)
        } else {
            clamped
        }
    }

    fn ratio(&self) -> f64 {
        let span = self.max - self.min;
        if span <= 0.0 {
            0.0
        } else {
            ((self.value.get() - self.min) / span).clamp(0.0, 1.0)
        }
    }

    fn step_by(&self, delta: f64) {
        let cur = untrack(|| self.value.get());
        let next = self.clamped(cur + delta);
        if (next - cur).abs() > f64::EPSILON {
            self.value.set(next);
        }
    }
}

/// Returns the current normalized `[0.0, 1.0]` slider ratio inside a [`Root`] subtree.
#[inline]
pub fn use_slider_ratio() -> f64 {
    try_use_context::<SliderContext>().map_or(0.0, |c| c.ratio())
}

/// Root container managing numeric value, range bounds, and keyboard stepping for a Slider.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default)] value: OptProp<f64>,
    #[prop(default = 0.0)] default_value: f64,
    #[prop(default = 0.0)] min: f64,
    #[prop(default = 100.0)] max: f64,
    #[prop(default = 1.0)] step: f64,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] orientation: Orientation,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<f64>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let val_sig = use_controlled_signal(value, default_value, on_value_change);
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();
    let ctx = SliderContext {
        value: val_sig.clone(),
        min,
        max,
        step,
        disabled: dis_copy,
    };
    provide_context(ctx.clone());

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || dis_copy.get()));
    mods.push(AnyModifier::new(table_effect(dis_prop, move |tx, node, d: &bool| {
        tx.edit::<Interaction>(node).focusable(!*d).disabled(*d);
    })));
    mods.extend_list(with);

    let aria_orient = match orientation {
        Orientation::Horizontal => AriaOrientation::Horizontal,
        Orientation::Vertical => AriaOrientation::Vertical,
    };
    let aria = AriaProps::new()
        .role(AriaRole::Slider)
        .orientation(aria_orient)
        .label(accessibility_label);

    let ctx_key = ctx.clone();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("slider-root")
        .aria(aria)
        .class(class)
        .with(mods)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if untrack(|| ctx_key.disabled.get()) {
                return;
            }
            let s = if ctx_key.step > 0.0 { ctx_key.step } else { 1.0 };
            match cx.event().key() {
                "ArrowRight" | "ArrowUp" => ctx_key.step_by(s),
                "ArrowLeft" | "ArrowDown" => ctx_key.step_by(-s),
                "PageUp" => ctx_key.step_by(s * 10.0),
                "PageDown" => ctx_key.step_by(-s * 10.0),
                "Home" => ctx_key.value.set(ctx_key.min),
                "End" => ctx_key.value.set(ctx_key.max),
                _ => {}
            }
        });
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Unstyled slider track element (`data-slot="slider-track"`).
#[component]
pub fn Track(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("slider-track")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Unstyled active fill range element (`data-slot="slider-range"`).
#[component]
pub fn Range(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("slider-range")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}

/// Unstyled slider thumb element (`data-slot="slider-thumb"`).
#[component]
pub fn Thumb(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("slider-thumb")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}
