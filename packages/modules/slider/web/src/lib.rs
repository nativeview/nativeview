//! Web DOM & SSR adapter for `nativeview-slider` (`WebTableSystem`).
//!
//! - For standalone `SliderStyle::Default` nodes (`!has_visual_children`), renders a native
//!   `<input type="range">` with `min`, `max`, `step` (honoring `snap_to_ticks` when
//!   `tick_count >= 2`, or `"any"` when continuous/non-dividing so `max` stays reachable), `value`,
//!   `disabled`, `aria-orientation="vertical"` (when vertical), fallback `aria-label`,
//!   `data-nv-slider*` attributes, live DOM `.value`/`.disabled` IDL sync, controlled
//!   `input`/`change` forwarding (`SliderEvent::{Change, Commit}`) with drift snapback, `keydown`
//!   `preventDefault()` when Rust handles slider navigation keys, and `@layer nv-base` styles
//!   strictly below `@layer nv-s`.
//! - For standalone `SliderStyle::Fluid` nodes (`!has_visual_children`), renders a thumbless
//!   rounded capsule slider (`<div role="slider" data-nv-slider-style="fluid">`) styled in
//!   `@layer nv-base` with press-expansion spring transition (`cubic-bezier(0.22,1.2,0.36,1)`),
//!   rubber-band edge overscroll (`SliderEvent::Stretch` with `0.0` on release), bidirectional
//!   `neutral_value` fill + anchor marker, tick dots (`tick_count >= 2`, `snap_to_ticks`), full
//!   ARIA + APG keyboard navigation, RTL, vertical orientation, disabled state, tint, and SSR.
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

mod fluid;
#[cfg(target_arch = "wasm32")]
mod wasm;

use nativeview_abi::ColorRgba;
use nativeview_abi::num::format_f64;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_slider::{Slider, SliderStyle};
use nativeview_store::{NodeId, NodeStore, NvTable, SharedNodeSlotTable, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Interaction, Layout, has_visual_children};

use fluid::{format_u16, resolve_fluid_state, resolve_range};

pub use fluid::{
    FluidSliderState, SLIDER_FLUID_BASE_CLASS, SLIDER_FLUID_BASE_CSS,
    SLIDER_FLUID_HORIZONTAL_CLASS, SLIDER_FLUID_HORIZONTAL_CSS, SLIDER_FLUID_PARTS_CSS,
    SLIDER_FLUID_PARTS_RULE_KEY, SLIDER_FLUID_VERTICAL_CLASS, SLIDER_FLUID_VERTICAL_CSS,
    fluid_pointer_sample, fluid_step_for_key, fluid_track_transform_css, write_fluid_inner_html,
};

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
    | (1u32 << Slider::STEP.word())
    | (1u32 << Slider::TICK_COUNT.word())
    | (1u32 << Slider::SNAP_TO_TICKS.word());
const SLIDER_DISABLED_MASK: u32 = 1u32 << Slider::DISABLED.word();
const SLIDER_VERTICAL_MASK: u32 = 1u32 << Slider::VERTICAL.word();
const SLIDER_LABEL_MASK: u32 = 1u32 << Slider::LABEL.word();
const SLIDER_FLUID_META_MASK: u32 = (1u32 << Slider::STYLE.word())
    | (1u32 << Slider::NEUTRAL_VALUE.word())
    | (1u32 << Slider::TICK_COUNT.word())
    | (1u32 << Slider::SNAP_TO_TICKS.word());
const SLIDER_FLUID_INNER_MASK: u32 =
    SLIDER_RANGE_MASK | SLIDER_DISABLED_MASK | SLIDER_VERTICAL_MASK | SLIDER_FLUID_META_MASK;

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreSliderAttrs {
    role: bool,
    orientation: bool,
    value_min: bool,
    value_max: bool,
    value_now: bool,
    disabled: bool,
    label: bool,
    tab_index: Option<i16>,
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
            tab_index: interaction.as_ref().and_then(|i| i.tab_index()),
        }
    }
}

/// Pure predicate for whether `SliderWebSystem` should `preventDefault()` on a `keydown`
/// targeting a standalone `<input type="range" data-nv-slider>` or fluid slider that has an active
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

/// [`WebTableSystem`] plugin for [`Slider`] (`nv.slider`).
#[derive(Debug, Default, Clone)]
pub struct SliderWebSystem {
    committed_values: SharedNodeSlotTable<String>,
    fluid_states: SharedNodeSlotTable<FluidSliderState>,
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
        self.committed_values.len()
    }

    /// Number of currently mounted standalone fluid capsule slider nodes tracked for lazy `wasm32`
    /// pointer drag and keyboard stepping.
    #[inline]
    pub fn active_fluid_count(&self) -> usize {
        self.fluid_states.len()
    }

    /// Returns the last Rust-committed value string tracked for standalone `<input type="range">`
    /// `node`, if currently mounted.
    #[inline]
    pub fn committed_value(&self, node: NodeId) -> Option<String> {
        self.committed_values.lock().get(node).cloned()
    }

    /// Returns the last Rust-committed [`FluidSliderState`] tracked for standalone fluid `node`.
    #[inline]
    pub fn committed_fluid_state(&self, node: NodeId) -> Option<FluidSliderState> {
        self.fluid_states.lock().get(node).copied()
    }

    fn record_committed_value(&self, node: NodeId, val_str: &str) -> bool {
        let mut map = self.committed_values.lock();
        match map.get_mut(node) {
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

    fn record_fluid_state(&self, node: NodeId, state: FluidSliderState) -> bool {
        let mut map = self.fluid_states.lock();
        match map.get_mut(node) {
            Some(existing) => {
                *existing = state;
                false
            }
            None => {
                map.insert(node, state);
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
            | WebTableCaps::SSR_INNER
            | WebTableCaps::STYLE
            | WebTableCaps::REMOVE_NODE
            | WebTableCaps::ROOT_LISTENERS
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet::of([Accessibility::slot(), Interaction::slot(), Layout::slot()])
    }

    #[inline]
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        if has_visual_children(store, node) {
            return None;
        }
        match store.try_row::<Slider>(node).map(|r| r.style()) {
            Some(SliderStyle::Fluid) => Some("div"),
            _ => Some("input"),
        }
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
        let is_fluid = row.style() == SliderStyle::Fluid;
        let is_fluid_standalone = is_fluid && !has_visual_children(store, node);
        let effective_disabled = row.disabled() || core.disabled;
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
            if is_fluid_standalone && !effective_disabled && core.tab_index.is_none() {
                write_attr("tabindex", "0", out);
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
        if is_fluid {
            write_attr("data-nv-slider-style", "fluid", out);
        }
        if row.vertical() {
            write_attr("data-nv-slider-vertical", "true", out);
        }
        if effective_disabled {
            write_attr("data-nv-slider-disabled", "true", out);
        }
        if let Some(nv) = row.neutral_value().filter(|v| v.is_finite()) {
            write_attr("data-nv-slider-neutral", format_f64(&mut num, f64::from(nv)), out);
        }
        let tc = row.tick_count();
        if tc >= 2 {
            let mut ubuf = [0u8; 8];
            write_attr("data-nv-slider-ticks", format_u16(&mut ubuf, tc), out);
            if row.snap_to_ticks() {
                write_attr("data-nv-slider-snap-ticks", "true", out);
            }
        }
    }

    fn write_ssr_inner(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Slider>(node) else {
            return false;
        };
        if row.style() != SliderStyle::Fluid {
            return false;
        }
        let core = CoreSliderAttrs::resolve(store, node);
        let state = resolve_fluid_state(store, node, &row, core.disabled);
        write_fluid_inner_html(state, out);
        true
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
        let is_fluid = row.style() == SliderStyle::Fluid;
        if is_fluid {
            out.push_at_rule(SLIDER_FLUID_PARTS_RULE_KEY, SLIDER_FLUID_PARTS_CSS);
        }
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(64);
            decls.push_str("--nv-slider-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            if is_fluid {
                decls.push(';');
            } else {
                decls.push_str(";accent-color:var(--nv-slider-tint);");
            }
            out.push_hashed_base_class_rule("nv-sl-", decls);
        }
        if is_fluid {
            out.push_base_class_rule(SLIDER_FLUID_BASE_CLASS, SLIDER_FLUID_BASE_CSS);
            if row.vertical() {
                out.push_base_class_rule(SLIDER_FLUID_VERTICAL_CLASS, SLIDER_FLUID_VERTICAL_CSS);
            } else {
                out.push_base_class_rule(SLIDER_FLUID_HORIZONTAL_CLASS, SLIDER_FLUID_HORIZONTAL_CSS);
            }
        } else {
            out.push_base_class_rule(SLIDER_BASE_CLASS, SLIDER_BASE_CSS);
            if row.vertical() {
                out.push_base_class_rule(SLIDER_VERTICAL_CLASS, SLIDER_VERTICAL_CSS);
            } else {
                out.push_base_class_rule(SLIDER_HORIZONTAL_CLASS, SLIDER_HORIZONTAL_CSS);
            }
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
        let is_fluid = row.style() == SliderStyle::Fluid;
        let is_fluid_standalone = is_fluid && !has_visual_children(store, node);
        let disabled = row.disabled();
        let effective_disabled = disabled || core.disabled;
        let vertical = row.vertical();

        let (lo, hi, step, val) = resolve_range(&row);
        let mut val_buf = [0u8; 24];
        let val_str = format_f64(&mut val_buf, f64::from(val));
        let is_new_input = if is_input {
            self.fluid_states.remove(node);
            self.record_committed_value(node, val_str)
        } else if is_fluid_standalone {
            self.committed_values.remove(node);
            let fstate = resolve_fluid_state(store, node, &row, core.disabled);
            self.record_fluid_state(node, fstate)
        } else {
            self.committed_values.remove(node);
            self.fluid_states.remove(node);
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
            if is_fluid_standalone && core.tab_index.is_none() {
                if effective_disabled {
                    ctx.remove_attr(node, "tabindex");
                } else {
                    ctx.set_attr(node, "tabindex", "0");
                }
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

        if sync_all || watched_only || (dirty_words & SLIDER_FLUID_META_MASK) != 0 {
            if is_fluid {
                ctx.set_attr(node, "data-nv-slider-style", "fluid");
            } else {
                ctx.remove_attr(node, "data-nv-slider-style");
            }
            if let Some(nv) = row.neutral_value().filter(|v| v.is_finite()) {
                ctx.set_attr(node, "data-nv-slider-neutral", format_f64(&mut num, f64::from(nv)));
            } else {
                ctx.remove_attr(node, "data-nv-slider-neutral");
            }
            let tc = row.tick_count();
            if tc >= 2 {
                let mut ubuf = [0u8; 8];
                ctx.set_attr(node, "data-nv-slider-ticks", format_u16(&mut ubuf, tc));
                if row.snap_to_ticks() {
                    ctx.set_attr(node, "data-nv-slider-snap-ticks", "true");
                } else {
                    ctx.remove_attr(node, "data-nv-slider-snap-ticks");
                }
            } else {
                ctx.remove_attr(node, "data-nv-slider-ticks");
                ctx.remove_attr(node, "data-nv-slider-snap-ticks");
            }
        }

        if is_fluid_standalone
            && (sync_all || watched_only || (dirty_words & SLIDER_FLUID_INNER_MASK) != 0)
        {
            let state = resolve_fluid_state(store, node, &row, core.disabled);
            let mut html = String::with_capacity(128);
            write_fluid_inner_html(state, &mut html);
            if ctx.current_inner_html(node) != Some(html.as_str()) {
                ctx.set_inner_html(node, html);
            }
        }

        #[cfg(target_arch = "wasm32")]
        if let Some(el) = ctx.live_element {
            if is_input
                && (sync_all
                    || watched_only
                    || (dirty_words & (SLIDER_RANGE_MASK | SLIDER_DISABLED_MASK)) != 0)
            {
                nativeview_backend_web::sync_dom_control(el, val_str, effective_disabled);
            } else if is_fluid_standalone
                && effective_disabled
                && (sync_all || watched_only || (dirty_words & SLIDER_DISABLED_MASK) != 0)
            {
                wasm::clear_fluid_live_style(el);
            }
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.committed_values.remove(node);
        self.fluid_states.remove(node);
    }

    fn reset(&self) {
        self.committed_values.clear();
        self.fluid_states.clear();
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        wasm::attach_root_listeners(ctx, &self.committed_values, &self.fluid_states);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, tag: &str, el: &web_sys::Element) {
        let Some(row) = store.try_row::<Slider>(node) else {
            return;
        };
        let core = CoreSliderAttrs::resolve(store, node);
        if tag.eq_ignore_ascii_case("input") {
            let (_, _, _, val) = resolve_range(&row);
            let mut num = [0u8; 24];
            let val_str = format_f64(&mut num, f64::from(val));
            self.fluid_states.remove(node);
            self.record_committed_value(node, val_str);
            let disabled = row.disabled() || core.disabled;
            nativeview_backend_web::sync_dom_control(el, val_str, disabled);
        } else if !has_visual_children(store, node) && row.style() == SliderStyle::Fluid {
            self.committed_values.remove(node);
            let state = resolve_fluid_state(store, node, &row, core.disabled);
            self.record_fluid_state(node, state);
            let mut html = String::with_capacity(128);
            write_fluid_inner_html(state, &mut html);
            el.set_inner_html(&html);
        }
    }
}

/// Registers [`SliderWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(SliderWebSystem::new());
}

#[cfg(test)]
mod tests;
