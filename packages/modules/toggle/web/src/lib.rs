//! Web DOM & SSR adapter for `nativeview-toggle` (`WebTableSystem`).
//!
//! - For standalone `nv.toggle` nodes (`!has_visual_children`), renders a native
//!   `<input type="checkbox" role="switch">` with `checked`, `disabled`, `aria-checked`,
//!   `aria-label`, `data-nv-toggle-checked`, live DOM `.checked`/`.disabled` IDL sync plus
//!   order-independent controlled snapback (post-dispatch microtask on `click` + synchronous
//!   `change`) on `wasm32`, and `@layer nv-base` styles (static base
//!   classes + hashed `--nv-toggle-tint` / `accent-color` rules that diff across dark/light SSR
//!   polarities) strictly below user `TypedStyle` (`@layer nv-s`).
//! - For composite switches that own visual children (such as `nativeview-ui::Switch`), leaves
//!   the element tag and children untouched while syncing ARIA and `data-nv-toggle-*` attributes.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_toggle_web::register(web.table_registry_mut());
//! ```

#![warn(missing_docs)]

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Interaction, has_visual_children};
use nativeview_toggle::Toggle;

/// Static `@layer nv-base` class name for standalone `<input type="checkbox" role="switch">`.
pub const TOGGLE_BASE_CLASS: &str = "nv-toggle";
/// Static `@layer nv-base` CSS declarations for standalone switches (strictly below `@layer nv-s`).
pub const TOGGLE_BASE_CSS: &str =
    "appearance:auto;display:inline-block;min-width:22px;width:auto;min-height:22px;height:auto;margin:0;cursor:pointer;";
/// Static `@layer nv-base` class name applied when a standalone switch is disabled.
pub const TOGGLE_DISABLED_CLASS: &str = "nv-toggle-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone switches.
pub const TOGGLE_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";

const TOGGLE_CHECKED_MASK: u32 = 1u32 << Toggle::CHECKED.word();
const TOGGLE_DISABLED_MASK: u32 = 1u32 << Toggle::DISABLED.word();
const TOGGLE_LABEL_MASK: u32 = 1u32 << Toggle::LABEL.word();

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreToggleAttrs {
    role: bool,
    checked: bool,
    disabled: bool,
    label: bool,
}

impl CoreToggleAttrs {
    #[inline]
    fn resolve(store: &NodeStore, node: NodeId) -> Self {
        let a11y = (node != NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        let interaction = store.try_row::<Interaction>(node);
        Self {
            role: a11y.as_ref().and_then(|a| a.role()).is_some(),
            checked: a11y.as_ref().and_then(|a| a.checked()).is_some(),
            disabled: interaction.as_ref().is_some_and(|i| i.disabled()),
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn sync_input_idl_props(el: &web_sys::Element, checked: bool, disabled: bool) {
    use wasm_bindgen::JsCast;
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        if inp.checked() != checked {
            inp.set_checked(checked);
        }
        if inp.disabled() != disabled {
            inp.set_disabled(disabled);
        }
    }
}

/// [`WebTableSystem`] plugin for [`Toggle`] (`nv.toggle`).
#[derive(Debug, Default, Clone)]
pub struct ToggleWebSystem {
    committed_checked: Arc<Mutex<HashMap<NodeId, bool>>>,
}

impl ToggleWebSystem {
    /// Creates a new [`ToggleWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mounted standalone `<input type="checkbox">` toggle nodes tracked for
    /// lazy `wasm32` root controlled-snapback listener attachment.
    #[inline]
    pub fn active_input_count(&self) -> usize {
        self.committed_checked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    fn microtask_owner_key(&self) -> usize {
        Arc::as_ptr(&self.committed_checked) as usize
    }
}

impl WebTableSystem for ToggleWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Toggle::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        110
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
        let Some(row) = store.try_row::<Toggle>(node) else {
            return;
        };
        let core = CoreToggleAttrs::resolve(store, node);
        let is_input = tag.eq_ignore_ascii_case("input");
        let checked_str = if row.checked() { "true" } else { "false" };

        if is_input {
            write_attr("type", "checkbox", out);
            out.push_str(" switch");
            if row.checked() {
                out.push_str(" checked");
            }
            if !core.disabled && row.disabled() {
                out.push_str(" disabled");
            }
        }
        if !core.role {
            write_attr("role", "switch", out);
        }
        if !core.checked {
            write_attr("aria-checked", checked_str, out);
        }
        if !core.disabled && row.disabled() {
            write_attr("aria-disabled", "true", out);
        }
        let label = row.label();
        if !core.label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        write_attr("data-nv-toggle-checked", checked_str, out);
        if row.disabled() {
            write_attr("data-nv-toggle-disabled", "true", out);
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
        let Some(row) = store.try_row::<Toggle>(node) else {
            return;
        };
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(64);
            decls.push_str("--nv-toggle-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            decls.push_str(";accent-color:var(--nv-toggle-tint);");
            out.push_hashed_base_class_rule("nv-t-", decls);
        }
        out.push_base_class_rule(TOGGLE_BASE_CLASS, TOGGLE_BASE_CSS);
        if row.disabled()
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            out.push_base_class_rule(TOGGLE_DISABLED_CLASS, TOGGLE_DISABLED_CSS);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Toggle>(node) else {
            return;
        };
        let core = CoreToggleAttrs::resolve(store, node);
        let is_input = ctx.resolved_tag(store, node).eq_ignore_ascii_case("input");
        let checked = row.checked();
        let disabled = row.disabled();
        let checked_str = if checked { "true" } else { "false" };
        let (is_new_input, was_input) = {
            let mut active = self
                .committed_checked
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if is_input {
                (active.insert(node, checked).is_none(), false)
            } else {
                (false, active.remove(&node).is_some())
            }
        };
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX || is_new_input;

        if sync_all || watched_only || !is_input {
            ctx.sync_fallback_attr(node, "role", core.role, Some("switch"));
        }
        if sync_all || watched_only {
            if is_input {
                ctx.set_attr(node, "type", "checkbox");
                ctx.set_attr(node, "switch", "");
            } else if was_input {
                ctx.remove_attr(node, "type");
                ctx.remove_attr(node, "switch");
            }
        }

        if sync_all || watched_only || (dirty_words & TOGGLE_CHECKED_MASK) != 0 {
            if is_input {
                if checked {
                    ctx.set_attr(node, "checked", "");
                } else {
                    ctx.remove_attr(node, "checked");
                }
            } else {
                ctx.remove_attr(node, "checked");
            }
            ctx.sync_fallback_attr(node, "aria-checked", core.checked, Some(checked_str));
            ctx.set_attr(node, "data-nv-toggle-checked", checked_str);
        }

        if sync_all || watched_only || (dirty_words & TOGGLE_DISABLED_MASK) != 0 {
            if is_input {
                ctx.sync_fallback_attr(node, "disabled", core.disabled, disabled.then_some(""));
            } else if was_input && !core.disabled {
                ctx.remove_attr(node, "disabled");
            }
            ctx.sync_fallback_attr(
                node,
                "aria-disabled",
                core.disabled,
                disabled.then_some("true"),
            );
            if disabled {
                ctx.set_attr(node, "data-nv-toggle-disabled", "true");
            } else {
                ctx.remove_attr(node, "data-nv-toggle-disabled");
            }
        }

        if sync_all || watched_only || (dirty_words & TOGGLE_LABEL_MASK) != 0 {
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
                || (dirty_words & (TOGGLE_CHECKED_MASK | TOGGLE_DISABLED_MASK)) != 0)
            && let Some(el) = ctx.live_element
        {
            sync_input_idl_props(el, checked, disabled || core.disabled);
        }
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.committed_checked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&node);
    }

    fn reset(&self) {
        self.committed_checked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        #[cfg(target_arch = "wasm32")]
        nativeview_backend_web::microtask::cancel_owner_microtasks(self.microtask_owner_key());
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let has_active = !self
            .committed_checked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        if !has_active {
            nativeview_backend_web::microtask::cancel_owner_microtasks(self.microtask_owner_key());
            ctx.detach();
            return;
        }
        if ctx.is_attached() {
            return;
        }
        // Snap controlled `<input type="checkbox">` `.checked` back to the last Rust-committed
        // value without calling `ev.prevent_default()` (which would trigger the browser's
        // post-dispatch canceled-activation revert and clobber accepted synchronous Rust commits).
        // On `click`, defer snapback to a microtask so every click listener on `root` (including
        // `attach_click`, regardless of registration order) runs first; on `change` (which fires
        // strictly after `click`), snap synchronously before paint.
        let snap_now = |committed: &Arc<Mutex<HashMap<NodeId, bool>>>,
                        target_id: NodeId,
                        inp: &web_sys::HtmlInputElement| {
            if let Some(&expected) = committed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&target_id)
                && inp.checked() != expected
            {
                inp.set_checked(expected);
            }
        };
        let attach_snap = |ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>,
                           dom_event: &'static str,
                           defer_microtask: bool| {
            let r = ctx.root.clone();
            let committed = Arc::clone(&self.committed_checked);
            let owner_key = self.microtask_owner_key();
            ctx.on_root(dom_event, false, move |ev| {
                use wasm_bindgen::JsCast;
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                if !el.has_attribute("data-nv-toggle-checked") {
                    return;
                }
                let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() else {
                    return;
                };
                if !inp.type_().eq_ignore_ascii_case("checkbox") {
                    return;
                }
                let chain = nativeview_backend_web::collect_ancestors(&el, &r);
                let Some(&(target_id, _)) = chain.first() else {
                    return;
                };
                if defer_microtask {
                    let committed = Arc::clone(&committed);
                    let inp = inp.clone();
                    nativeview_backend_web::microtask::enqueue_microtask(owner_key, move || {
                        if inp.is_connected() {
                            snap_now(&committed, target_id, &inp);
                        }
                    });
                } else {
                    snap_now(&committed, target_id, inp);
                }
            });
        };
        attach_snap(ctx, "click", true);
        attach_snap(ctx, "change", false);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(row) = store.try_row::<Toggle>(node) {
            if el.tag_name().eq_ignore_ascii_case("input") && !has_visual_children(store, node) {
                self.committed_checked
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(node, row.checked());
            } else {
                self.committed_checked
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&node);
            }
            let disabled = row.disabled() || CoreToggleAttrs::resolve(store, node).disabled;
            sync_input_idl_props(el, row.checked(), disabled);
        }
    }
}

/// Registers [`ToggleWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(ToggleWebSystem::new());
}

#[cfg(test)]
mod tests;
