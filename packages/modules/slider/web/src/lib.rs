//! Web DOM & SSR adapter for `nativeview-slider` (`WebTableSystem`).
//!
//! - For standalone `nv.slider` nodes (`!has_visual_children`), renders a native
//!   `<input type="range">` with `min`, `max`, `step` (`"any"` when continuous or non-dividing so
//!   `max` stays reachable), `value`, `disabled`, `aria-orientation="vertical"` (when vertical),
//!   fallback `aria-label`, `data-nv-slider=""`, live DOM `.value`/`.disabled` IDL sync,
//!   controlled `input`/`change` forwarding (`SliderEvent::{Change, Commit}`) with drift snapback
//!   when Rust rejects or lacks a listener, `keydown` `preventDefault()` when Rust handles slider
//!   navigation keys, and `@layer nv-base` styles (`.nv-slider`, mutually exclusive `.nv-slider-h`
//!   / `.nv-slider-v`, `.nv-slider-dis`, and hashed `--nv-slider-tint` / `accent-color` rules)
//!   strictly below user `TypedStyle` (`@layer nv-s`).
//! - For composite sliders that own visual children, leaves the element tag and children untouched
//!   while syncing ARIA and `data-nv-slider*` attributes.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_slider_web::register(web.table_registry_mut());
//! ```

#![warn(missing_docs)]

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
#[cfg(target_arch = "wasm32")]
use nativeview_abi::InteractionEvent;
use nativeview_abi::hash::HashMap;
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

/// Shared static `@layer nv-base` class name for standalone `<input type="range">`.
pub const SLIDER_BASE_CLASS: &str = "nv-slider";
/// Shared static `@layer nv-base` CSS declarations for standalone sliders (strictly below `@layer nv-s`).
pub const SLIDER_BASE_CSS: &str = "appearance:auto;display:inline-block;margin:0;cursor:pointer;";
/// Static `@layer nv-base` class name applied when a standalone slider is horizontal.
pub const SLIDER_HORIZONTAL_CLASS: &str = "nv-slider-h";
/// Static `@layer nv-base` CSS declarations for horizontal standalone sliders.
pub const SLIDER_HORIZONTAL_CSS: &str = "width:160px;height:28px;";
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

/// Pure predicate for whether `SliderWebSystem` should `preventDefault()` on a `keydown`
/// targeting a standalone `<input type="range" data-nv-slider>` that has an active
/// `InteractionEvent::KeyDown` listener so Rust remains the single source of truth for stepping.
#[inline]
pub fn should_prevent_slider_key(
    key: &str,
    meta: bool,
    ctrl: bool,
    alt: bool,
    is_composing: bool,
) -> bool {
    !meta
        && !ctrl
        && !alt
        && !is_composing
        && matches!(
            key,
            "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "Home" | "End" | "PageUp" | "PageDown"
        )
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
    // Emit `step="any"` when continuous OR when `step` does not evenly divide `hi - lo` so `max`
    // remains reachable on HTML `<input type="range">` (matching `quantize_slider_value`).
    let step = (raw_step.is_finite() && raw_step > 0.0 && hi > lo)
        .then_some(raw_step)
        .filter(|&s| {
            let count = (f64::from(hi) - f64::from(lo)) / f64::from(s);
            count.is_finite() && (count - count.round()).abs() <= 1e-4 * count.abs().max(1.0)
        });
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
    committed_values: Arc<Mutex<HashMap<NodeId, String>>>,
}

impl SliderWebSystem {
    /// Creates a new [`SliderWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mounted standalone `<input type="range">` nodes tracked for lazy
    /// `wasm32` root `input`/`change`/`keydown` listener attachment and controlled drift snapback.
    #[inline]
    pub fn active_input_count(&self) -> usize {
        self.committed_values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Returns the last Rust-committed value string tracked for standalone `<input type="range">`
    /// `node`, if currently mounted.
    #[inline]
    pub fn committed_value(&self, node: NodeId) -> Option<String> {
        self.committed_values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .cloned()
    }

    fn record_committed_value(&self, node: NodeId, val_str: &str) -> bool {
        let mut map = self
            .committed_values
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match map.get_mut(&node) {
            Some(existing) => {
                if existing != val_str {
                    existing.clear();
                    existing.push_str(val_str);
                }
                false
            }
            None => {
                map.insert(node, val_str.to_owned());
                true
            }
        }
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
        if row.disabled() || core.disabled {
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
        } else {
            out.push_base_class_rule(SLIDER_HORIZONTAL_CLASS, SLIDER_HORIZONTAL_CSS);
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
        let effective_disabled = disabled || core.disabled;
        let vertical = row.vertical();

        let (lo, hi, step, val) = resolve_range(&row);
        let mut val_buf = [0u8; 24];
        let val_str = format_f64(&mut val_buf, f64::from(val));
        let is_new_input = if is_input {
            self.record_committed_value(node, val_str)
        } else {
            self.committed_values
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&node);
            false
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
            if is_input {
                ctx.set_attr(node, "min", format_f64(&mut num, f64::from(lo)));
                ctx.set_attr(node, "max", format_f64(&mut num, f64::from(hi)));
                let step_str = match step {
                    Some(s) => format_f64(&mut num, f64::from(s)),
                    None => "any",
                };
                ctx.set_attr(node, "step", step_str);
                ctx.set_attr(node, "value", val_str);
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
                ctx.sync_fallback_attr(node, "aria-valuenow", core.value_now, Some(val_str));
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
            if effective_disabled {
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
            sync_slider_idl_props(el, val_str, effective_disabled);
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.committed_values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&node);
    }

    fn reset(&self) {
        self.committed_values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let has_active = !self
            .committed_values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        if !has_active {
            ctx.detach();
            return;
        }
        if ctx.is_attached() {
            return;
        }

        let attach_range_event = |ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>,
                                  dom_event: &'static str,
                                  ev_kind: SliderEvent| {
            let r = ctx.root.clone();
            let sinks = ctx.sinks.clone();
            let committed = Arc::clone(&self.committed_values);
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
                if !inp.type_().eq_ignore_ascii_case("range") {
                    return;
                }
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                let Some(&(target_id, _)) = chain.first() else {
                    return;
                };
                let snap_to_committed = |inp: &web_sys::HtmlInputElement| {
                    if let Some(expected) = committed
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get(&target_id)
                        .cloned()
                        && inp.value() != expected
                    {
                        inp.set_value(&expected);
                    }
                };
                if inp.disabled() {
                    snap_to_committed(inp);
                    return;
                }
                let listener = sinks
                    .find(&chain, |st, n| st.listens::<Slider>(n, ev_kind))
                    .map(|&(id, _)| id);
                let parsed = inp.value().parse::<f32>().ok().filter(|v| v.is_finite());
                if let (Some(id), Some(val)) = (listener, parsed) {
                    sinks.emit(|q, sid, ts| match ev_kind {
                        SliderEvent::Change => q.push_slider_change(sid, id, ts, val),
                        SliderEvent::Commit => q.push_slider_commit(sid, id, ts, val),
                    });
                    // Snap back if Rust rejected, clamped, or quantized the value differently.
                    snap_to_committed(inp);
                } else {
                    snap_to_committed(inp);
                }
            });
        };

        attach_range_event(ctx, "input", SliderEvent::Change);
        attach_range_event(ctx, "change", SliderEvent::Commit);

        // Prevent native browser `<input type="range">` stepping on arrows/Home/End/PageUp/PageDown
        // whenever a Rust `InteractionEvent::KeyDown` listener handles keyboard navigation.
        let r_key = ctx.root.clone();
        let sinks_key = ctx.sinks.clone();
        ctx.on_root("keydown", false, move |ev| {
            use wasm_bindgen::JsCast;
            let Some(ke) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
                return;
            };
            if !should_prevent_slider_key(
                &ke.key(),
                ke.meta_key(),
                ke.ctrl_key(),
                ke.alt_key(),
                ke.is_composing(),
            ) {
                return;
            }
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if !el.has_attribute("data-nv-slider")
                || !el
                    .dyn_ref::<web_sys::HtmlInputElement>()
                    .is_some_and(|inp| inp.type_().eq_ignore_ascii_case("range"))
            {
                return;
            }
            let chain = nativeview_backend_web::collect_ancestors(&el, &r_key);
            if sinks_key
                .find(&chain, |st, id| st.listens::<Interaction>(id, InteractionEvent::KeyDown))
                .is_some()
            {
                ev.prevent_default();
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(row) = store.try_row::<Slider>(node) {
            let (_, _, _, val) = resolve_range(&row);
            let mut num = [0u8; 24];
            let val_str = format_f64(&mut num, f64::from(val));
            self.record_committed_value(node, val_str);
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
