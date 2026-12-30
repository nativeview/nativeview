//! Unstyled compound NumberField primitive (`number_field::{Root, Input, Increment, Decrement,
//! ScrubArea, NumberFieldConfig, use_number_field_presentation, use_number_field_value}`).
//!
//! Provides an editable `nv.text_input` control with clamped/step-snapped numeric parsing on
//! blur, submit, and `Enter`, keyboard stepping (`ArrowUp`/`ArrowDown`/`PageUp`/`PageDown`/
//! `Home`/`End`), pointer drag scrubbing ([`ScrubArea`]), optional [`PresentationPolicy`]
//! resolution, and WAI-ARIA range attributes (`aria-valuenow`, `aria-valuemin`, `aria-valuemax`,
//! `aria-valuetext`).
//!
//! Note: [`AriaRole`] does not currently define a `SpinButton` variant, so [`Input`] emits
//! [`AriaRole::TextBox`] paired with `aria-valuenow`/`aria-valuemin`/`aria-valuemax`/`aria-valuetext`.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, CursorKind, Interaction, PointerCaptureMode};
use nativeview_text_input::{
    InputKind, InputMode, TextInput as TextInputTable, TextInputEvent, TextInputValue,
};
use nativeview_view::{
    component, table_effect, table_value, use_controlled_signal, AnyModifier, AnyView, AriaProps,
    ControlledSignal, LeafNode, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::focus::Orientation;
use crate::presentation::{
    use_presentation_mode, PresentationCaps, PresentationMode, PresentationPolicy,
};
use crate::pressable::Pressable;

/// Pure numeric stepping, clamping, parsing, and formatting configuration for [`Root`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberFieldConfig {
    /// Minimum allowed value.
    pub min: f64,
    /// Maximum allowed value.
    pub max: f64,
    /// Step increment for arrow keys, stepper buttons, and scrub dragging.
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

    /// Parses a trimmed finite numeric string, returning `None` for empty or invalid input.
    #[must_use]
    pub fn parse(&self, raw: &str) -> Option<f64> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        trimmed.parse::<f64>().ok().filter(|v| v.is_finite())
    }

    /// Formats `value` using `self.precision`.
    #[must_use]
    pub fn format(&self, value: f64) -> String {
        format!("{value:.prec$}", prec = self.precision)
    }

    #[inline]
    fn allows_decimal(&self) -> bool {
        self.precision > 0 || (self.step.is_finite() && self.step.fract() != 0.0)
    }
}

#[derive(Clone)]
struct NumberFieldContext {
    value: ControlledSignal<f64>,
    draft: LocalSignal<Option<String>>,
    value_gen: LocalSignal<u32>,
    config: NumberFieldConfig,
    disabled: CopyProp<bool>,
    presentation: PresentationMode,
}

impl NumberFieldContext {
    fn bump_gen(&self) {
        self.value_gen.with_mut(|g| *g = g.wrapping_add(1));
    }

    fn set_clamped(&self, next: f64) {
        let clamped = self.config.clamp_snap(next);
        if (untrack(|| self.value.get()) - clamped).abs() > f64::EPSILON {
            self.value.set(clamped);
        }
    }

    fn set_clamped_and_sync(&self, next: f64) {
        self.draft.set(None);
        self.set_clamped(next);
        self.bump_gen();
    }

    fn commit_text(&self, raw: &str) {
        if let Some(parsed) = self.config.parse(raw) {
            self.set_clamped(parsed);
        }
        self.draft.set(None);
        self.bump_gen();
    }

    fn commit_draft(&self) {
        let pending = untrack(|| self.draft.get());
        if let Some(raw) = pending {
            self.commit_text(&raw);
        }
    }

    fn step_by(&self, delta: f64) {
        if untrack(|| self.disabled.get())
            || self.config.step <= 0.0
            || !self.config.step.is_finite()
            || delta == 0.0
            || !delta.is_finite()
        {
            return;
        }
        let cur = untrack(|| self.value.get());
        self.set_clamped_and_sync(cur + delta);
    }

    fn handle_step_key(&self, key: &str) -> bool {
        if untrack(|| self.disabled.get()) {
            return false;
        }
        match key {
            "ArrowUp" => {
                self.step_by(self.config.step);
                true
            }
            "ArrowDown" => {
                self.step_by(-self.config.step);
                true
            }
            "PageUp" if self.config.large_step > 0.0 && self.config.large_step.is_finite() => {
                self.step_by(self.config.large_step);
                true
            }
            "PageDown" if self.config.large_step > 0.0 && self.config.large_step.is_finite() => {
                self.step_by(-self.config.large_step);
                true
            }
            "Home" if self.config.min.is_finite() => {
                self.set_clamped_and_sync(self.config.min);
                true
            }
            "End" if self.config.max.is_finite() => {
                self.set_clamped_and_sync(self.config.max);
                true
            }
            _ => false,
        }
    }
}

/// Returns the resolved [`PresentationMode`] for the enclosing [`Root`] number field.
#[inline]
pub fn use_number_field_presentation() -> PresentationMode {
    try_use_context::<NumberFieldContext>()
        .map_or(PresentationMode::Custom, |c| c.presentation)
}

/// Returns the current reactive numeric value of the enclosing [`Root`] number field, if mounted.
#[inline]
pub fn use_number_field_value() -> Option<f64> {
    try_use_context::<NumberFieldContext>().map(|c| c.value.get())
}

/// Root provider managing numeric value, bounds, step, [`PresentationPolicy`], and keyboard
/// shortcuts for a NumberField.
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
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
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
    let mode = untrack(|| use_presentation_mode(presentation.get(), PresentationCaps::ALL));
    let ctx = NumberFieldContext {
        value: val_sig,
        draft: LocalSignal::new(None),
        value_gen: LocalSignal::new(0),
        config,
        disabled: dis_copy,
        presentation: mode,
    };
    provide_context(ctx.clone());

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || dis_copy.get()));
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node).disabled(*d);
        },
    )));
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("number-field-root")
        .aria(AriaProps::new().role(AriaRole::Group).label(accessibility_label))
        .class(class)
        .with(mods)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if ctx.handle_step_key(cx.event().key()) {
                cx.stop_propagation();
            }
        });
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Editable native text input (`nv.text_input`) parsing and committing typed numeric edits on
/// blur, submit, and `Enter`, emitting `aria-valuenow`, `aria-valuemin`, `aria-valuemax`, and
/// `aria-valuetext`.
#[component]
pub fn Input(
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let ctx = try_use_context::<NumberFieldContext>();
    let placeholder_copy = placeholder.into_copy();
    let nv_copy = nv_style.into_copy();

    let row_prop = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            let mut row = TextInputValue {
                input_kind: InputKind::Number,
                ..TextInputValue::default()
            };
            if let Some(c) = ctx.as_ref() {
                row.input_mode = if c.config.allows_decimal() {
                    InputMode::Decimal
                } else {
                    InputMode::Numeric
                };
                row.value = c
                    .draft
                    .get()
                    .unwrap_or_else(|| c.config.format(c.value.get()));
                row.value_gen = c.value_gen.get();
                row.read_only = c.disabled.get();
            }
            if let Some(ph) = placeholder_copy.get() {
                row.placeholder = ph.into_owned();
            }
            row
        }
    }));

    let mut aria = AriaProps::new()
        .role(AriaRole::TextBox)
        .label(accessibility_label);
    if let Some(c) = ctx.as_ref() {
        let val_sig = c.value;
        let cfg = c.config;
        aria = aria
            .value_now(move || Some(val_sig.get() as f32))
            .value_text(move || Some(Cow::Owned(cfg.format(val_sig.get()))));
        if cfg.min.is_finite() {
            aria = aria.value_min(Some(cfg.min as f32));
        }
        if cfg.max.is_finite() {
            aria = aria.value_max(Some(cfg.max as f32));
        }
    }

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.disabled.get())
    }));
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node)
                .focusable(!*d)
                .disabled(*d)
                .captures_text_keys(true);
        },
    )));
    mods.push(table_value::<TextInputValue, _>(row_prop));
    mods.extend_list(with);

    let mut leaf = LeafNode::new()
        .test_id(test_id)
        .data_slot("number-field-input")
        .aria(aria)
        .class(class)
        .with(mods);

    if let Some(c) = ctx {
        let c_change = c.clone();
        let c_submit = c.clone();
        let c_blur = c.clone();
        let c_key = c;

        leaf = leaf
            .on_event::<TextInputTable>(TextInputEvent::Change, move |cx| {
                if untrack(|| c_change.disabled.get()) {
                    return;
                }
                let raw = cx.event().text().to_owned();
                c_change.draft.set(Some(raw));
            })
            .on_event::<TextInputTable>(TextInputEvent::Submit, move |cx| {
                if untrack(|| c_submit.disabled.get()) {
                    return;
                }
                let raw = cx.event().text();
                if !raw.is_empty() {
                    c_submit.commit_text(raw);
                } else {
                    c_submit.commit_draft();
                }
            })
            .on_blur(move |_| {
                if !untrack(|| c_blur.disabled.get()) {
                    c_blur.commit_draft();
                }
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if untrack(|| c_key.disabled.get()) {
                    return;
                }
                let key = cx.event().key();
                if key == "Enter" {
                    cx.stop_propagation();
                    c_key.commit_draft();
                } else if c_key.handle_step_key(key) {
                    cx.stop_propagation();
                }
            });
    }

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        leaf = leaf.style(move || nv_copy.get().unwrap_or_default());
    }
    leaf
}

/// Pointer drag-scrubbing region (`data-slot="number-field-scrub-area"`).
///
/// Captures the primary pointer on `PointerDown` and steps the enclosing [`Root`] value
/// proportionally to pointer movement (`delta / pixels_per_step * step`).
#[component]
pub fn ScrubArea(
    #[prop(default = 4.0)] pixels_per_step: f32,
    #[prop(default = Orientation::Horizontal)] direction: Orientation,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = try_use_context::<NumberFieldContext>();
    let nv_copy = nv_style.into_copy();
    let pps = if pixels_per_step.is_finite() && pixels_per_step >= 1.0 {
        f64::from(pixels_per_step)
    } else {
        1.0
    };
    let scrub_origin: Rc<Cell<Option<(f32, f64, i64)>>> = Rc::new(Cell::new(None));

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| c.disabled.get())
    }));
    let cursor = match direction {
        Orientation::Horizontal => CursorKind::ColResize,
        Orientation::Vertical => CursorKind::RowResize,
    };
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node)
                .disabled(*d)
                .cursor(if *d { CursorKind::NotAllowed } else { cursor })
                .capture_mode(if *d {
                    PointerCaptureMode::None
                } else {
                    PointerCaptureMode::OnPrimaryDown
                });
        },
    )));
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("number-field-scrub-area")
        .class(class)
        .with(mods);

    if let Some(c) = ctx {
        let origin_down = Rc::clone(&scrub_origin);
        let origin_move = Rc::clone(&scrub_origin);
        let origin_up = Rc::clone(&scrub_origin);
        let origin_cancel = scrub_origin;
        let c_down = c.clone();
        let c_move = c;

        node = node
            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                if untrack(|| c_down.disabled.get())
                    || cx.event().pointer_button() != 0
                    || c_down.config.step <= 0.0
                    || !c_down.config.step.is_finite()
                {
                    return;
                }
                let coord = match direction {
                    Orientation::Horizontal => cx.event().x(),
                    Orientation::Vertical => cx.event().y(),
                };
                let start_val = untrack(|| c_down.value.get());
                origin_down.set(Some((coord, start_val, 0)));
                let _ = cx.set_pointer_capture(cx.current_target());
            })
            .on_pointer(InteractionEvent::PointerMove, move |cx| {
                if untrack(|| c_move.disabled.get()) {
                    return;
                }
                if let Some((start_coord, start_val, last_steps)) = origin_move.get() {
                    let cur = match direction {
                        Orientation::Horizontal => cx.event().x(),
                        Orientation::Vertical => cx.event().y(),
                    };
                    let delta_px = match direction {
                        Orientation::Horizontal => f64::from(cur - start_coord),
                        Orientation::Vertical => f64::from(start_coord - cur),
                    };
                    let steps = (delta_px / pps).trunc() as i64;
                    if steps != last_steps {
                        origin_move.set(Some((start_coord, start_val, steps)));
                        c_move.set_clamped_and_sync(
                            start_val + (steps as f64) * c_move.config.step,
                        );
                    }
                }
            })
            .on_pointer(InteractionEvent::PointerUp, move |cx| {
                if origin_up.take().is_some() {
                    let _ = cx.release_pointer_capture(cx.current_target());
                }
            })
            .on_pointer(InteractionEvent::PointerCancel, move |cx| {
                if origin_cancel.take().is_some() {
                    let _ = cx.release_pointer_capture(cx.current_target());
                }
            });
    }

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Increment stepper button (`+step`).
#[component]
pub fn Increment(
    #[prop(default)] test_id: OptTextProp,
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
        .test_id(test_id)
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
    #[prop(default)] test_id: OptTextProp,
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
        .test_id(test_id)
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
mod tests;
