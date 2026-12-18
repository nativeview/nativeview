//! Web DOM & SSR adapter for `nativeview-checkbox` (`WebTableSystem`).
//!
//! - For standalone `nv.checkbox` nodes (`!has_visual_children`), renders a native
//!   `<input type="checkbox">` with `checked` (only when `Checked`), `disabled`,
//!   `aria-checked="true|false|mixed"`, fallback `aria-label`, `data-nv-checkbox-state`, live DOM
//!   `.checked`/`.indeterminate`/`.disabled` IDL sync plus order-independent controlled snapback
//!   (post-dispatch microtask on `click` + synchronous `change`) on `wasm32`, and `@layer nv-base`
//!   styles (static base classes + hashed `--nv-checkbox-tint` /
//!   `accent-color` rules that diff across dark/light SSR polarities) strictly below user
//!   `TypedStyle` (`@layer nv-s`).
//! - For composite checkboxes that own visual children, leaves the element tag and children
//!   untouched while syncing ARIA and `data-nv-checkbox-*` attributes.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_checkbox_web::register(web.table_registry_mut());
//! ```

#![warn(missing_docs)]

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
#[cfg(target_arch = "wasm32")]
use nativeview_abi::InteractionEvent;
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_checkbox::{Checkbox, CheckboxState};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Interaction, has_visual_children};

/// Static `@layer nv-base` class name for standalone `<input type="checkbox">`.
pub const CHECKBOX_BASE_CLASS: &str = "nv-checkbox";
/// Static `@layer nv-base` CSS declarations for standalone checkboxes (strictly below `@layer nv-s`).
pub const CHECKBOX_BASE_CSS: &str =
    "appearance:auto;display:inline-block;width:20px;height:20px;margin:0;cursor:pointer;";
/// Static `@layer nv-base` class name applied when a standalone checkbox is disabled.
pub const CHECKBOX_DISABLED_CLASS: &str = "nv-checkbox-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone checkboxes.
pub const CHECKBOX_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";

const CB_STATE_MASK: u32 = 1u32 << Checkbox::STATE.word();
const CB_DISABLED_MASK: u32 = 1u32 << Checkbox::DISABLED.word();
const CB_LABEL_MASK: u32 = 1u32 << Checkbox::LABEL.word();

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreCheckboxAttrs {
    role: bool,
    checked: bool,
    disabled: bool,
    effective_disabled: bool,
    label: bool,
}

impl CoreCheckboxAttrs {
    #[inline]
    fn resolve(store: &NodeStore, node: NodeId, row_disabled: bool) -> Self {
        let a11y = (node != NodeId::ROOT)
            .then(|| store.try_row::<Accessibility>(node))
            .flatten();
        let core_disabled = store
            .try_row::<Interaction>(node)
            .is_some_and(|i| i.disabled());
        Self {
            role: a11y.as_ref().and_then(|a| a.role()).is_some(),
            checked: a11y.as_ref().and_then(|a| a.checked()).is_some(),
            disabled: core_disabled,
            effective_disabled: row_disabled || core_disabled,
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
        }
    }
}

/// Pure predicate for whether `CheckboxWebSystem` should `preventDefault()` on a `keydown`
/// targeting a standalone `<input type="checkbox" data-nv-checkbox-state>` that has an active
/// `InteractionEvent::KeyDown` listener (preventing browser double-toggle on `Space` even when
/// `role="checkbox"` is omitted on raw `nv.checkbox` nodes).
#[inline]
pub fn should_prevent_checkbox_key(
    key: &str,
    meta: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
    is_composing: bool,
) -> bool {
    !meta && !ctrl && !alt && !shift && !is_composing && key == " "
}

#[cfg(target_arch = "wasm32")]
fn sync_checkbox_idl_props(el: &web_sys::Element, state: CheckboxState, disabled: bool) {
    use wasm_bindgen::JsCast;
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        let checked = state.is_checked();
        let indet = state.is_indeterminate();
        if inp.checked() != checked {
            inp.set_checked(checked);
        }
        if inp.indeterminate() != indet {
            inp.set_indeterminate(indet);
        }
        if inp.disabled() != disabled {
            inp.set_disabled(disabled);
        }
    }
}

/// [`WebTableSystem`] plugin for [`Checkbox`] (`nv.checkbox`).
#[derive(Debug, Default, Clone)]
pub struct CheckboxWebSystem {
    committed_states: Arc<Mutex<HashMap<NodeId, CheckboxState>>>,
}

impl CheckboxWebSystem {
    /// Creates a new [`CheckboxWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mounted standalone `<input type="checkbox">` nodes tracked for lazy
    /// `wasm32` root controlled-snapback listener attachment.
    #[inline]
    pub fn active_input_count(&self) -> usize {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    fn microtask_owner_key(&self) -> usize {
        Arc::as_ptr(&self.committed_states) as usize
    }
}

impl WebTableSystem for CheckboxWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Checkbox::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        108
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
        let Some(row) = store.try_row::<Checkbox>(node) else {
            return;
        };
        let core = CoreCheckboxAttrs::resolve(store, node, row.disabled());
        let is_input = tag.eq_ignore_ascii_case("input");
        let state = row.state();

        if is_input {
            write_attr("type", "checkbox", out);
            if state.is_checked() {
                out.push_str(" checked");
            }
            if !core.disabled && row.disabled() {
                out.push_str(" disabled");
            }
        } else if !core.role {
            write_attr("role", "checkbox", out);
        }
        if !core.checked {
            write_attr("aria-checked", state.as_aria_str(), out);
        }
        if !core.disabled && row.disabled() {
            write_attr("aria-disabled", "true", out);
        }
        let label = row.label();
        if !core.label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        write_attr("data-nv-checkbox-state", state.keyword(), out);
        if core.effective_disabled {
            write_attr("data-nv-checkbox-disabled", "true", out);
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
        let Some(row) = store.try_row::<Checkbox>(node) else {
            return;
        };
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(64);
            decls.push_str("--nv-checkbox-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            decls.push_str(";accent-color:var(--nv-checkbox-tint);");
            out.push_hashed_base_class_rule("nv-cb-", decls);
        }
        out.push_base_class_rule(CHECKBOX_BASE_CLASS, CHECKBOX_BASE_CSS);
        if row.disabled()
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            out.push_base_class_rule(CHECKBOX_DISABLED_CLASS, CHECKBOX_DISABLED_CSS);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Checkbox>(node) else {
            return;
        };
        let disabled = row.disabled();
        let core = CoreCheckboxAttrs::resolve(store, node, disabled);
        let is_input = ctx.resolved_tag(store, node).eq_ignore_ascii_case("input");
        let state = row.state();
        let is_new_input = {
            let mut active = self
                .committed_states
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if is_input {
                active.insert(node, state).is_none()
            } else {
                active.remove(&node);
                false
            }
        };
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX || is_new_input;

        if sync_all || watched_only {
            if is_input {
                ctx.set_attr(node, "type", "checkbox");
                ctx.sync_fallback_attr(node, "role", core.role, None);
            } else {
                ctx.remove_attr(node, "type");
                ctx.sync_fallback_attr(node, "role", core.role, Some("checkbox"));
            }
        }

        if sync_all || watched_only || (dirty_words & CB_STATE_MASK) != 0 {
            if is_input && state.is_checked() {
                ctx.set_attr(node, "checked", "");
            } else {
                ctx.remove_attr(node, "checked");
            }
            ctx.sync_fallback_attr(node, "aria-checked", core.checked, Some(state.as_aria_str()));
            ctx.set_attr(node, "data-nv-checkbox-state", state.keyword());
        }

        if sync_all || watched_only || (dirty_words & CB_DISABLED_MASK) != 0 {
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
            if core.effective_disabled {
                ctx.set_attr(node, "data-nv-checkbox-disabled", "true");
            } else {
                ctx.remove_attr(node, "data-nv-checkbox-disabled");
            }
        }

        if sync_all || watched_only || (dirty_words & CB_LABEL_MASK) != 0 {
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
                || (dirty_words & (CB_STATE_MASK | CB_DISABLED_MASK)) != 0)
            && let Some(el) = ctx.live_element
        {
            sync_checkbox_idl_props(el, state, core.effective_disabled);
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
        #[cfg(target_arch = "wasm32")]
        nativeview_backend_web::microtask::cancel_owner_microtasks(self.microtask_owner_key());
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        let has_active = !self
            .committed_states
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
        // Snap controlled `<input type="checkbox">` `.checked` / `.indeterminate` back to the last
        // Rust-committed `CheckboxState` without calling `ev.prevent_default()` (which would cause
        // the browser's post-dispatch canceled-activation revert to clobber accepted synchronous
        // Rust commits). On `click`, defer snapback to a microtask so every click listener on
        // `root` (including `attach_click`, regardless of registration order) runs first; on
        // `change` (which fires strictly after `click`), snap synchronously before paint.
        let snap_now = |committed: &Arc<Mutex<HashMap<NodeId, CheckboxState>>>,
                        target_id: NodeId,
                        inp: &web_sys::HtmlInputElement| {
            if let Some(&expected) = committed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&target_id)
            {
                let checked = expected.is_checked();
                let indet = expected.is_indeterminate();
                if inp.checked() != checked {
                    inp.set_checked(checked);
                }
                if inp.indeterminate() != indet {
                    inp.set_indeterminate(indet);
                }
            }
        };
        let attach_snap = |ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>,
                           dom_event: &'static str,
                           defer_microtask: bool| {
            let r = ctx.root.clone();
            let committed = Arc::clone(&self.committed_states);
            let owner_key = self.microtask_owner_key();
            ctx.on_root(dom_event, false, move |ev| {
                use wasm_bindgen::JsCast;
                let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                    return;
                };
                if !el.has_attribute("data-nv-checkbox-state") {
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
        // Prevent browser default Space toggle on raw `<input type="checkbox" data-nv-checkbox-state>`
        // (even without explicit `role="checkbox"`) whenever a Rust `KeyDown` listener handles it.
        let r_key = ctx.root.clone();
        let sinks_key = ctx.sinks.clone();
        ctx.on_root("keydown", false, move |ev| {
            use wasm_bindgen::JsCast;
            let Some(ke) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
                return;
            };
            if !should_prevent_checkbox_key(
                &ke.key(),
                ke.meta_key(),
                ke.ctrl_key(),
                ke.alt_key(),
                ke.shift_key(),
                ke.is_composing(),
            ) {
                return;
            }
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if !el.has_attribute("data-nv-checkbox-state")
                || !el
                    .dyn_ref::<web_sys::HtmlInputElement>()
                    .is_some_and(|inp| inp.type_().eq_ignore_ascii_case("checkbox"))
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
        if let Some(row) = store.try_row::<Checkbox>(node) {
            if el.tag_name().eq_ignore_ascii_case("input") && !has_visual_children(store, node) {
                self.committed_states
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(node, row.state());
            } else {
                self.committed_states
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&node);
            }
            let disabled = CoreCheckboxAttrs::resolve(store, node, row.disabled()).effective_disabled;
            sync_checkbox_idl_props(el, row.state(), disabled);
        }
    }
}

/// Registers [`CheckboxWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(CheckboxWebSystem::new());
}

#[cfg(test)]
mod tests;
