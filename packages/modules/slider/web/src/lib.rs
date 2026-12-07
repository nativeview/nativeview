//! Web DOM & SSR adapter for `nativeview-slider` (`WebTableSystem`).
//!
//! - For standalone `nv.slider` nodes (`!has_visual_children`), renders a native
//!   `<input type="range">` with `min`, `max`, `step` (`"any"` when `step <= 0.0`), `value`,
//!   `disabled`, `aria-orientation="vertical"` (when vertical), fallback `aria-label`,
//!   `data-nv-slider=""`, live DOM `.value`/`.disabled` IDL sync plus `input` -> `SliderEvent::Change`
//!   and `change` -> `SliderEvent::Commit` forwarding on `wasm32`, and `@layer nv-base` styles
//!   (static base classes + hashed `--nv-slider-tint` / `accent-color` rules that diff cleanly
//!   across dark/light SSR polarities) strictly below user `TypedStyle` (`@layer nv-s`).
//! - For composite sliders that own visual children, leaves the element tag and children untouched
//!   while syncing ARIA and `data-nv-slider*` attributes.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_abi::hash::HashSet;
use nativeview_abi::num::format_f64;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_slider::{Slider, SliderRef, normalize_slider_bounds};
#[cfg(target_arch = "wasm32")]
use nativeview_slider::{SliderEvent, SliderEventBufExt};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Interaction, has_visual_children};

/// Static `@layer nv-base` class name for standalone `<input type="range">`.
pub const SLIDER_BASE_CLASS: &str = "nv-slider";
/// Static `@layer nv-base` CSS declarations for standalone sliders (strictly below `@layer nv-s`).
pub const SLIDER_BASE_CSS: &str =
    "appearance:auto;display:inline-block;width:160px;height:28px;margin:0;cursor:pointer;";
/// Static `@layer nv-base` class name applied when a standalone slider is vertical.
pub const SLIDER_VERTICAL_CLASS: &str = "nv-slider-v";
/// Static `@layer nv-base` CSS declarations for vertical standalone sliders.
pub const SLIDER_VERTICAL_CSS: &str =
    "width:28px;height:160px;writing-mode:vertical-lr;direction:rtl;";
/// Static `@layer nv-base` class name applied when a standalone slider is disabled.
pub const SLIDER_DISABLED_CLASS: &str = "nv-slider-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone sliders.
pub const SLIDER_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";

const SLIDER_RANGE_MASK: u32 = (1u32 << Slider::VALUE.word())
    | (1u32 << Slider::MIN.word())
    | (1u32 << Slider::MAX.word())
    | (1u32 << Slider::STEP.word());
const SLIDER_DISABLED_MASK: u32 = 1u32 << Slider::DISABLED.word();
const SLIDER_VERTICAL_MASK: u32 = 1u32 << Slider::VERTICAL.word();
const SLIDER_LABEL_MASK: u32 = 1u32 << Slider::LABEL.word();

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreSliderAttrs {
    role: bool,
    orientation: bool,
    value_min: bool,
    value_max: bool,
    value_now: bool,
    disabled: bool,
    label: bool,
}

impl CoreSliderAttrs {
    #[inline]
    fn resolve(store: &NodeStore, node: NodeId) -> Self {
        let a11y = (node != NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        let interaction = store.try_row::<Interaction>(node);
        Self {
            role: a11y.as_ref().and_then(|a| a.role()).is_some(),
            orientation: a11y.as_ref().and_then(|a| a.orientation()).is_some(),
            value_min: a11y.as_ref().and_then(|a| a.value_min()).is_some(),
            value_max: a11y.as_ref().and_then(|a| a.value_max()).is_some(),
            value_now: a11y.as_ref().and_then(|a| a.value_now()).is_some(),
            disabled: interaction.as_ref().is_some_and(|i| i.disabled()),
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
        }
    }
}

#[inline]
fn resolve_range(row: &SliderRef<'_>) -> (f32, f32, Option<f32>, f32) {
    let (lo, hi) = normalize_slider_bounds(row.min(), row.max());
    let raw_val = row.value();
    let val = if raw_val.is_finite() {
        let c = raw_val.clamp(lo, hi);
        if c == 0.0 { 0.0 } else { c }
    } else {
        lo
    };
    let raw_step = row.step();
    let step = (raw_step.is_finite() && raw_step > 0.0).then_some(raw_step);
    (lo, hi, step, val)
}

#[cfg(target_arch = "wasm32")]
fn sync_slider_idl_props(el: &web_sys::Element, val_str: &str, disabled: bool) {
    use wasm_bindgen::JsCast;
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        if inp.value() != val_str {
            inp.set_value(val_str);
        }
        if inp.disabled() != disabled {
            inp.set_disabled(disabled);
        }
    }
}

/// [`WebTableSystem`] plugin for [`Slider`] (`nv.slider`).
#[derive(Debug, Default, Clone)]
pub struct SliderWebSystem {
    active_inputs: Arc<Mutex<HashSet<NodeId>>>,
}

impl SliderWebSystem {
    /// Creates a new [`SliderWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mounted standalone `<input type="range">` nodes tracked for lazy
    /// `wasm32` root `input`/`change` listener attachment.
    #[inline]
    pub fn active_input_count(&self) -> usize {
        self.active_inputs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }
}

impl WebTableSystem for SliderWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Slider::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        109
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::STYLE
            | WebTableCaps::REMOVE_NODE
            | WebTableCaps::ROOT_LISTENERS
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Accessibility::slot().bit() | Interaction::slot().bit())
    }

    #[inline]
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        (!has_visual_children(store, node)).then_some("input")
    }

    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        tag: &str,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Slider>(node) else {
            return;
        };
        let core = CoreSliderAttrs::resolve(store, node);
        let is_input = tag.eq_ignore_ascii_case("input");
        let (lo, hi, step, val) = resolve_range(&row);
        let mut num = [0u8; 24];

        if is_input {
            write_attr("type", "range", out);
            write_attr("min", format_f64(&mut num, f64::from(lo)), out);
            write_attr("max", format_f64(&mut num, f64::from(hi)), out);
            let step_str = match step {
                Some(s) => format_f64(&mut num, f64::from(s)),
                None => "any",
            };
            write_attr("step", step_str, out);
            write_attr("value", format_f64(&mut num, f64::from(val)), out);
            if !core.disabled && row.disabled() {
                out.push_str(" disabled");
            }
        } else {
            if !core.role {
                write_attr("role", "slider", out);
            }
            if !core.value_min {
                write_attr("aria-valuemin", format_f64(&mut num, f64::from(lo)), out);
            }
            if !core.value_max {
                write_attr("aria-valuemax", format_f64(&mut num, f64::from(hi)), out);
            }
            if !core.value_now {
                write_attr("aria-valuenow", format_f64(&mut num, f64::from(val)), out);
            }
        }
        if !core.orientation && row.vertical() {
            write_attr("aria-orientation", "vertical", out);
        }
        if !core.disabled && row.disabled() {
            write_attr("aria-disabled", "true", out);
        }
        let label = row.label();
        if !core.label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        write_attr("data-nv-slider", "", out);
        if row.vertical() {
            write_attr("data-nv-slider-vertical", "true", out);
        }
        if row.disabled() {
            write_attr("data-nv-slider-disabled", "true", out);
        }
    }

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        if has_visual_children(store, node) {
            return;
        }
        let Some(row) = store.try_row::<Slider>(node) else {
            return;
        };
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(64);
            decls.push_str("--nv-slider-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            decls.push_str(";accent-color:var(--nv-slider-tint);");
            out.push_hashed_base_class_rule("nv-sl-", decls);
        }
        out.push_base_class_rule(SLIDER_BASE_CLASS, SLIDER_BASE_CSS);
        if row.vertical() {
            out.push_base_class_rule(SLIDER_VERTICAL_CLASS, SLIDER_VERTICAL_CSS);
        }
        if row.disabled()
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            out.push_base_class_rule(SLIDER_DISABLED_CLASS, SLIDER_DISABLED_CSS);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Slider>(node) else {
            return;
        };
        let core = CoreSliderAttrs::resolve(store, node);
        let is_input = ctx.resolved_tag(store, node).eq_ignore_ascii_case("input");
        let disabled = row.disabled();
        let vertical = row.vertical();
        let is_new_input = {
            let mut active = self.active_inputs.lock().unwrap_or_else(|e| e.into_inner());
            if is_input {
                active.insert(node)
            } else {
                active.remove(&node);
                false
            }
        };
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX || is_new_input;

        if sync_all || watched_only {
            ctx.set_attr(node, "data-nv-slider", "");
            if is_input {
                ctx.set_attr(node, "type", "range");
                ctx.sync_fallback_attr(node, "role", core.role, None);
            } else {
                ctx.remove_attr(node, "type");
                ctx.sync_fallback_attr(node, "role", core.role, Some("slider"));
            }
        }

        let mut num = [0u8; 24];
        if sync_all || watched_only || (dirty_words & SLIDER_RANGE_MASK) != 0 {
            let (lo, hi, step, val) = resolve_range(&row);
            if is_input {
                ctx.set_attr(node, "min", format_f64(&mut num, f64::from(lo)));
                ctx.set_attr(node, "max", format_f64(&mut num, f64::from(hi)));
                let step_str = match step {
                    Some(s) => format_f64(&mut num, f64::from(s)),
                    None => "any",
                };
                ctx.set_attr(node, "step", step_str);
                ctx.set_attr(node, "value", format_f64(&mut num, f64::from(val)));
                ctx.sync_fallback_attr(node, "aria-valuemin", core.value_min, None);
                ctx.sync_fallback_attr(node, "aria-valuemax", core.value_max, None);
                ctx.sync_fallback_attr(node, "aria-valuenow", core.value_now, None);
            } else {
                ctx.remove_attr(node, "min");
                ctx.remove_attr(node, "max");
                ctx.remove_attr(node, "step");
                ctx.remove_attr(node, "value");
                ctx.sync_fallback_attr(
                    node,
                    "aria-valuemin",
                    core.value_min,
                    Some(format_f64(&mut num, f64::from(lo))),
                );
                ctx.sync_fallback_attr(
                    node,
                    "aria-valuemax",
                    core.value_max,
                    Some(format_f64(&mut num, f64::from(hi))),
                );
                ctx.sync_fallback_attr(
                    node,
                    "aria-valuenow",
                    core.value_now,
                    Some(format_f64(&mut num, f64::from(val))),
                );
            }
        }

        if sync_all || watched_only || (dirty_words & SLIDER_VERTICAL_MASK) != 0 {
            ctx.sync_fallback_attr(
                node,
                "aria-orientation",
                core.orientation,
                vertical.then_some("vertical"),
            );
            if vertical {
                ctx.set_attr(node, "data-nv-slider-vertical", "true");
            } else {
                ctx.remove_attr(node, "data-nv-slider-vertical");
            }
        }

        if sync_all || watched_only || (dirty_words & SLIDER_DISABLED_MASK) != 0 {
            if is_input {
                ctx.sync_fallback_attr(node, "disabled", core.disabled, disabled.then_some(""));
            } else {
                ctx.remove_attr(node, "disabled");
            }
            ctx.sync_fallback_attr(
                node,
                "aria-disabled",
                core.disabled,
                disabled.then_some("true"),
            );
            if disabled {
                ctx.set_attr(node, "data-nv-slider-disabled", "true");
            } else {
                ctx.remove_attr(node, "data-nv-slider-disabled");
            }
        }

        if sync_all || watched_only || (dirty_words & SLIDER_LABEL_MASK) != 0 {
            let label = row.label();
            ctx.sync_fallback_attr(
                node,
                "aria-label",
                core.label,
                (!label.is_empty()).then_some(label),
            );
        }

        #[cfg(target_arch = "wasm32")]
        if is_input
            && (sync_all
                || watched_only
                || (dirty_words & (SLIDER_RANGE_MASK | SLIDER_DISABLED_MASK)) != 0)
            && let Some(el) = ctx.live_element
        {
            let (_, _, _, val) = resolve_range(&row);
            let val_str = format_f64(&mut num, f64::from(val));
            sync_slider_idl_props(el, val_str, disabled || core.disabled);
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.active_inputs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&node);
    }

    fn reset(&self) {
        self.active_inputs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let has_active = !self
            .active_inputs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        let slot = Slider::slot();
        let wants = ctx.state.has_active_slot_event(slot, SliderEvent::Change.event_id())
            || ctx.state.has_active_slot_event(slot, SliderEvent::Commit.event_id());
        if !has_active || !wants || ctx.suspended {
            ctx.detach();
            return;
        }
        if ctx.is_attached() {
            return;
        }

        let attach_event = |ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>,
                            dom_event: &'static str,
                            ev_kind: SliderEvent| {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            ctx.on_root(dom_event, false, move |ev| {
                use wasm_bindgen::JsCast;
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                if !el.has_attribute("data-nv-slider") {
                    return;
                }
                let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() else {
                    return;
                };
                if !inp.type_().eq_ignore_ascii_case("range") || inp.disabled() {
                    return;
                }
                let Ok(val) = inp.value().parse::<f32>() else {
                    return;
                };
                if !val.is_finite() {
                    return;
                }
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                if let Some(&(id, _)) = sinks.find(&chain, |st, n| st.listens::<Slider>(n, ev_kind))
                {
                    sinks.emit(|q, sid, ts| match ev_kind {
                        SliderEvent::Change => q.push_slider_change(sid, id, ts, val),
                        SliderEvent::Commit => q.push_slider_commit(sid, id, ts, val),
                    });
                }
            });
        };

        attach_event(ctx, "input", SliderEvent::Change);
        attach_event(ctx, "change", SliderEvent::Commit);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(row) = store.try_row::<Slider>(node) {
            let (_, _, _, val) = resolve_range(&row);
            let mut num = [0u8; 24];
            let val_str = format_f64(&mut num, f64::from(val));
            let disabled = row.disabled() || CoreSliderAttrs::resolve(store, node).disabled;
            sync_slider_idl_props(el, val_str, disabled);
        }
    }
}

/// Registers [`SliderWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(SliderWebSystem::new());
}

#[cfg(test)]
mod tests;
