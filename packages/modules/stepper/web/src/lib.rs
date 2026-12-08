//! Web DOM & SSR adapter for `nativeview-stepper` (`WebTableSystem`).
//!
//! - For standalone `nv.stepper` nodes (`!has_visual_children`), renders a semantic
//!   `<div class="nv nv-stepper" role="group">` (suppressing outer `tabindex` via
//!   `WebTableCaps::OWN_TABINDEX`) containing two `<button type="button"
//!   data-nv-stepper-op="dec|inc">` children (`−` / `+`), with in-place DOM patching preserving
//!   focus on `wasm32`, per-button `disabled` at boundaries when `!wraps` (avoiding compounded
//!   double-dimming when the whole control is disabled), RTL-aware keyboard stepping, and
//!   `@layer nv-base` light/dark `color-scheme` CSS strictly below `@layer nv-s`.
//! - For composite steppers that own visual children, leaves children untouched while syncing
//!   ARIA and `data-nv-stepper*` attributes.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

#[cfg(target_arch = "wasm32")]
mod dom;

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_stepper::{
    Stepper, StepperRef, can_decrement, can_increment, clamp_stepper_value,
    normalize_stepper_bounds, normalize_stepper_step,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{
    Accessibility, Direction, Interaction, Layout, has_visual_children,
};

/// Static `@layer nv-base` class name for standalone steppers.
pub const STEPPER_BASE_CLASS: &str = "nv-stepper";
/// Static `@layer nv-base` container CSS declarations for standalone steppers.
pub const STEPPER_BASE_CSS: &str = "display:inline-flex;flex-direction:row;align-items:stretch;width:94px;height:32px;border-radius:8px;border:1px solid color-mix(in srgb,CanvasText 22%,transparent);background:color-mix(in srgb,CanvasText 6%,Canvas);color:CanvasText;box-sizing:border-box;user-select:none;";
/// Static `@layer nv-base` class name applied when a standalone stepper is disabled.
pub const STEPPER_DISABLED_CLASS: &str = "nv-stepper-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone steppers.
pub const STEPPER_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";
/// Deduplication key for the `@layer nv-base` stepper button rules.
pub const STEPPER_PARTS_RULE_KEY: &str = "nv-stepper-parts";
/// `@layer nv-base` CSS rules styling inner `<button data-nv-stepper-op="dec|inc">` buttons.
pub const STEPPER_PARTS_CSS: &str = "@layer nv-base{.nv-stepper>button[data-nv-stepper-op]{flex:1 1 0;min-width:0;min-height:0;border:none;background:transparent;color:var(--nv-stepper-tint,inherit);font-family:inherit;font-size:16px;font-weight:500;line-height:1;display:flex;align-items:center;justify-content:center;cursor:pointer;padding:0;margin:0;box-sizing:border-box;position:relative;transition:background-color 120ms ease;}.nv-stepper>button[data-nv-stepper-op=\"dec\"]{border-start-start-radius:7px;border-end-start-radius:7px;}.nv-stepper>button[data-nv-stepper-op=\"inc\"]{border-start-end-radius:7px;border-end-end-radius:7px;border-inline-start:1px solid color-mix(in srgb,CanvasText 18%,transparent);}.nv-stepper>button[data-nv-stepper-op]:hover:not(:disabled){background:color-mix(in srgb,CanvasText 8%,transparent);}.nv-stepper>button[data-nv-stepper-op]:active:not(:disabled){background:color-mix(in srgb,CanvasText 14%,transparent);}@supports (color:light-dark(white,black)){.nv-stepper[data-nv-stepper]{background:light-dark(color-mix(in srgb,CanvasText 5%,Canvas),color-mix(in srgb,CanvasText 9%,Canvas));border-color:light-dark(color-mix(in srgb,CanvasText 20%,transparent),color-mix(in srgb,CanvasText 26%,transparent));}.nv-stepper>button[data-nv-stepper-op=\"inc\"]{border-inline-start-color:light-dark(color-mix(in srgb,CanvasText 16%,transparent),color-mix(in srgb,CanvasText 22%,transparent));}}.nv-stepper>button[data-nv-stepper-op]:focus-visible{outline:2px solid var(--nv-stepper-tint,AccentColor);outline-offset:2px;z-index:1;}.nv-stepper>button[data-nv-stepper-op]:disabled{cursor:not-allowed;}.nv-stepper:not([data-nv-stepper-disabled=\"true\"])>button[data-nv-stepper-op]:disabled{opacity:0.4;}@media (forced-colors:active){.nv-stepper>button[data-nv-stepper-op]:disabled{opacity:1!important;color:GrayText;}}}";

const STEP_STATE_MASK: u32 = (1u32 << Stepper::VALUE.word())
    | (1u32 << Stepper::MIN.word())
    | (1u32 << Stepper::MAX.word())
    | (1u32 << Stepper::STEP.word())
    | (1u32 << Stepper::WRAPS.word());
const STEP_DISABLED_MASK: u32 = 1u32 << Stepper::DISABLED.word();
const STEP_LABEL_MASK: u32 = 1u32 << Stepper::LABEL.word();

/// Tracked Rust-committed state for a standalone stepper node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CommittedStepperState {
    pub(crate) value: f32,
    pub(crate) min: f32,
    pub(crate) max: f32,
    pub(crate) step: f32,
    pub(crate) wraps: bool,
    pub(crate) disabled: bool,
    pub(crate) dec_disabled: bool,
    pub(crate) inc_disabled: bool,
    pub(crate) is_rtl: bool,
    pub(crate) button_tab_index: Option<i16>,
}

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
pub(crate) struct CoreStepperAttrs {
    pub(crate) role: bool,
    pub(crate) disabled: bool,
    pub(crate) effective_disabled: bool,
    pub(crate) label: bool,
    pub(crate) focusable: bool,
    pub(crate) tab_index: Option<i16>,
}

impl CoreStepperAttrs {
    #[inline]
    pub(crate) fn resolve(store: &NodeStore, node: NodeId, row_disabled: bool) -> Self {
        let a11y = (node != NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        let inter = store.try_row::<Interaction>(node);
        let core_disabled = inter.as_ref().is_some_and(|i| i.disabled());
        let focusable = inter.as_ref().is_none_or(|i| i.focusable());
        let tab_index = inter.as_ref().and_then(|i| i.tab_index());
        Self {
            role: a11y.as_ref().and_then(|a| a.role()).is_some(),
            disabled: core_disabled,
            effective_disabled: row_disabled || core_disabled,
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
            focusable,
            tab_index,
        }
    }
}

#[inline]
fn is_effective_rtl(store: &NodeStore, mut node: NodeId) -> bool {
    loop {
        if let Some(layout) = store.try_row::<Layout>(node) {
            match layout.direction() {
                Direction::Rtl => return true,
                Direction::Ltr => return false,
                Direction::Inherit => {}
            }
        }
        let Some(parent) = store.parent(node) else {
            return false;
        };
        if parent == node {
            return false;
        }
        node = parent;
    }
}

/// Returns `true` when `sync_retagged_element` should populate stepper `<button>` HTML for `node`.
#[inline]
pub fn should_sync_retagged_stepper(store: &NodeStore, node: NodeId, tag: &str) -> bool {
    tag.eq_ignore_ascii_case("div") && !has_visual_children(store, node)
}

#[inline]
pub(crate) fn resolve_stepper_state(
    store: &NodeStore,
    node: NodeId,
    row: &StepperRef<'_>,
    core: &CoreStepperAttrs,
) -> CommittedStepperState {
    let (min, max) = normalize_stepper_bounds(row.min(), row.max());
    let value = clamp_stepper_value(row.value(), min, max);
    let step = normalize_stepper_step(row.step());
    let wraps = row.wraps();
    let disabled = core.effective_disabled;
    let dec_disabled = !can_decrement(value, min, max, wraps, disabled);
    let inc_disabled = !can_increment(value, min, max, wraps, disabled);
    let button_tab_index = if let Some(ti) = core.tab_index {
        Some(ti)
    } else if !core.focusable {
        Some(-1)
    } else {
        None
    };
    CommittedStepperState {
        value,
        min,
        max,
        step,
        wraps,
        disabled,
        dec_disabled,
        inc_disabled,
        is_rtl: is_effective_rtl(store, node),
        button_tab_index,
    }
}

pub(crate) fn write_stepper_buttons_html(state: CommittedStepperState, out: &mut String) {
    let write_btn = |out: &mut String, op: &str, label: &str, glyph: &str, disabled: bool| {
        out.push_str("<button type=\"button\"");
        write_attr("data-nv-stepper-op", op, out);
        write_attr("aria-label", label, out);
        if let Some(ti) = state.button_tab_index {
            let _ = write!(out, " tabindex=\"{ti}\"");
        }
        if disabled {
            out.push_str(" disabled");
        }
        out.push('>');
        out.push_str(glyph);
        out.push_str("</button>");
    };
    write_btn(out, "dec", "Decrement", "\u{2212}", state.dec_disabled);
    write_btn(out, "inc", "Increment", "+", state.inc_disabled);
}

/// [`WebTableSystem`] plugin for [`Stepper`] (`nv.stepper`).
#[derive(Debug, Default, Clone)]
pub struct StepperWebSystem {
    committed_states: Arc<Mutex<HashMap<NodeId, CommittedStepperState>>>,
}

impl StepperWebSystem {
    /// Creates a new [`StepperWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mounted standalone stepper nodes tracked for lazy `wasm32` root
    /// click/keydown listener attachment.
    #[inline]
    pub fn active_control_count(&self) -> usize {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Returns the last Rust-committed value tracked for `node`.
    #[inline]
    pub fn committed_value(&self, node: NodeId) -> Option<f32> {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .map(|s| s.value)
    }

    fn record_committed_state(
        &self,
        node: NodeId,
        state: CommittedStepperState,
    ) -> Option<CommittedStepperState> {
        let mut map = self
            .committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(node, state)
    }
}

impl WebTableSystem for StepperWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Stepper::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        115
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::SSR_INNER
            | WebTableCaps::STYLE
            | WebTableCaps::REMOVE_NODE
            | WebTableCaps::ROOT_LISTENERS
            | WebTableCaps::OWN_TABINDEX
    }

    #[inline]
    fn owns_tabindex(&self, store: &NodeStore, node: NodeId) -> bool {
        !has_visual_children(store, node)
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Accessibility::slot().bit() | Interaction::slot().bit() | Layout::slot().bit())
    }

    #[inline]
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        (!has_visual_children(store, node)).then_some("div")
    }

    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        _tag: &str,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Stepper>(node) else {
            return;
        };
        let core = CoreStepperAttrs::resolve(store, node, row.disabled());
        if !core.role {
            write_attr("role", "group", out);
        }
        if !core.disabled && row.disabled() {
            write_attr("aria-disabled", "true", out);
        }
        let label = row.label();
        if !core.label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        write_attr("data-nv-stepper", "", out);
        if core.effective_disabled {
            write_attr("data-nv-stepper-disabled", "true", out);
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Stepper>(node) else {
            return false;
        };
        let core = CoreStepperAttrs::resolve(store, node, row.disabled());
        let state = resolve_stepper_state(store, node, &row, &core);
        write_stepper_buttons_html(state, out);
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
        let Some(row) = store.try_row::<Stepper>(node) else {
            return;
        };
        out.push_at_rule(
            STEPPER_PARTS_RULE_KEY.to_owned(),
            STEPPER_PARTS_CSS.to_owned(),
        );
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(48);
            decls.push_str("--nv-stepper-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            decls.push(';');
            out.push_hashed_base_class_rule("nv-stp-", decls);
        }
        out.push_base_class_rule(STEPPER_BASE_CLASS, STEPPER_BASE_CSS);
        if row.disabled()
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            out.push_base_class_rule(STEPPER_DISABLED_CLASS, STEPPER_DISABLED_CSS);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Stepper>(node) else {
            return;
        };
        let disabled = row.disabled();
        let core = CoreStepperAttrs::resolve(store, node, disabled);
        let is_standalone = ctx.resolved_tag(store, node).eq_ignore_ascii_case("div")
            && !has_visual_children(store, node);

        let committed = is_standalone.then(|| resolve_stepper_state(store, node, &row, &core));
        let (prev_state, was_standalone) = match committed {
            Some(st) => {
                let prev = self.record_committed_state(node, st);
                (prev, prev.is_some())
            }
            None => {
                let removed = self
                    .committed_states
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&node);
                (None, removed.is_some())
            }
        };
        let is_new = committed.is_some() && prev_state.is_none();
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX || is_new;

        if was_standalone && !is_standalone {
            ctx.clear_inner_html(node);
        }

        if sync_all || watched_only {
            ctx.set_attr(node, "data-nv-stepper", "");
            ctx.sync_fallback_attr(node, "role", core.role, Some("group"));
            if !is_standalone && !was_standalone {
                ctx.clear_inner_html(node);
            }
        }

        if let Some(st) = committed
            && (sync_all
                || watched_only
                || (dirty_words & (STEP_STATE_MASK | STEP_DISABLED_MASK)) != 0)
        {
            #[cfg(target_arch = "wasm32")]
            let patched_in_place = if !is_new
                && !ctx.is_retagged()
                && let Some(el) = ctx.live_element
            {
                dom::patch_stepper_in_place(el, st)
            } else {
                false
            };
            #[cfg(not(target_arch = "wasm32"))]
            let patched_in_place = false;

            if !patched_in_place {
                let mut html = String::with_capacity(192);
                write_stepper_buttons_html(st, &mut html);
                ctx.set_inner_html(node, html);
            }
        }

        if sync_all || watched_only || (dirty_words & STEP_DISABLED_MASK) != 0 {
            ctx.sync_fallback_attr(
                node,
                "aria-disabled",
                core.disabled,
                disabled.then_some("true"),
            );
            if core.effective_disabled {
                ctx.set_attr(node, "data-nv-stepper-disabled", "true");
            } else {
                ctx.remove_attr(node, "data-nv-stepper-disabled");
            }
        }

        if sync_all || watched_only || (dirty_words & STEP_LABEL_MASK) != 0 {
            let label = row.label();
            ctx.sync_fallback_attr(
                node,
                "aria-label",
                core.label,
                (!label.is_empty()).then_some(label),
            );
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&node);
    }

    fn reset(&self) {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        dom::sync_root_listeners(&self.committed_states, ctx);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        dom::sync_retagged_element(&self.committed_states, store, node, el);
    }
}

/// Registers [`StepperWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(StepperWebSystem::new());
}

#[cfg(test)]
mod tests;
