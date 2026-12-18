//! Web DOM & SSR adapter for `nativeview-select` (`WebTableSystem`).
//!
//! - For standalone `nv.select` nodes (`!has_visual_children`), renders a native `<select>` with
//!   `<option>` children (emitting a disabled hidden selected placeholder `<option>` when
//!   `selected_index < 0` or out of bounds), `disabled`, fallback `aria-label`, `data-nv-select=""`,
//!   live DOM `.selectedIndex`/`.disabled` IDL sync plus controlled `change` forwarding
//!   (`SelectEvent::Change`) with immediate snapback on `wasm32`, and `@layer nv-base` styles
//!   (`.nv-select`, `.nv-select-dis`, and hashed `--nv-select-tint` / `accent-color` rules)
//!   strictly below user `TypedStyle` (`@layer nv-s`).
//! - For composite selects that own visual children, leaves the element tag and children untouched
//!   while syncing ARIA and `data-nv-select*` attributes.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_select_web::register(web.table_registry_mut());
//! ```

#![warn(missing_docs)]

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_abi::hash::HashMap;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_backend_web::{
    ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_select::{Select, SelectRef, read_select_options};
#[cfg(target_arch = "wasm32")]
use nativeview_select::{SelectEvent, SelectEventBufExt};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Interaction, has_visual_children};

/// Static `@layer nv-base` class name for standalone `<select>`.
pub const SELECT_BASE_CLASS: &str = "nv-select";
/// Static `@layer nv-base` CSS declarations for standalone selects (strictly below `@layer nv-s`).
pub const SELECT_BASE_CSS: &str = "appearance:auto;display:inline-block;flex-direction:row;align-items:center;min-width:64px;height:36px;padding:0 10px;border-radius:6px;margin:0;font-family:inherit;font-size:14px;line-height:normal;cursor:pointer;box-sizing:border-box;";
/// Static `@layer nv-base` class name applied when a standalone select is disabled.
pub const SELECT_DISABLED_CLASS: &str = "nv-select-dis";
/// Static `@layer nv-base` CSS declarations for disabled standalone selects.
pub const SELECT_DISABLED_CSS: &str = "cursor:not-allowed;opacity:0.5;";

const SELECT_OPTIONS_MASK: u32 = (1u32 << Select::OPTIONS.word())
    | (1u32 << Select::SELECTED_INDEX.word())
    | (1u32 << Select::PLACEHOLDER.word());
const SELECT_DISABLED_MASK: u32 = 1u32 << Select::DISABLED.word();
const SELECT_LABEL_MASK: u32 = 1u32 << Select::LABEL.word();

/// Tracked Rust-committed DOM selection state for controlled `<select>` snapback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CommittedSelectState {
    dom_selected_index: i32,
    has_placeholder: bool,
    option_count: usize,
}

/// Core `Accessibility` / `Interaction` ownership flags shared identically by SSR and live DOM.
struct CoreSelectAttrs {
    role: bool,
    disabled: bool,
    effective_disabled: bool,
    label: bool,
}

impl CoreSelectAttrs {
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
            disabled: core_disabled,
            effective_disabled: row_disabled || core_disabled,
            label: a11y.as_ref().is_some_and(|a| !a.label().is_empty()),
        }
    }
}

/// Maps a browser `HTMLSelectElement.selectedIndex` back into a Rust option index for
/// [`SelectEvent::Change`].
///
/// Returns `None` when `dom_index` points at the synthetic hidden placeholder option (`0` when
/// `has_placeholder` is `true`) or is out of bounds, `Some(Some(i))` for a real option index,
/// and `Some(None)` when cleared (`dom_index < 0`).
#[inline]
pub const fn map_dom_select_index(
    dom_index: i32,
    has_placeholder: bool,
    option_count: usize,
) -> Option<Option<usize>> {
    if dom_index < 0 {
        return Some(None);
    }
    if has_placeholder {
        if dom_index == 0 {
            return None;
        }
        let idx = (dom_index - 1) as usize;
        if idx < option_count {
            Some(Some(idx))
        } else {
            None
        }
    } else {
        let idx = dom_index as usize;
        if idx < option_count {
            Some(Some(idx))
        } else {
            None
        }
    }
}

/// Returns `true` when `sync_retagged_element` should populate `<option>` HTML and sync
/// `HtmlSelectElement` IDL state for `node` (only standalone `<select>` elements with no visual
/// children).
#[inline]
pub fn should_sync_retagged_select(store: &NodeStore, node: NodeId, tag: &str) -> bool {
    tag.eq_ignore_ascii_case("select") && !has_visual_children(store, node)
}

#[inline]
fn resolve_select_state(store: &NodeStore, row: &SelectRef<'_>) -> (CommittedSelectState, Option<usize>) {
    let opts = read_select_options(store, row.options());
    let option_count = opts.map_or(0, |v| v.len());
    let raw_sel = row.selected_index();
    let selected_opt =
        (raw_sel >= 0 && (raw_sel as usize) < option_count).then_some(raw_sel as usize);
    let has_placeholder = selected_opt.is_none();
    (
        CommittedSelectState {
            dom_selected_index: match selected_opt {
                Some(i) => i as i32,
                None => 0,
            },
            has_placeholder,
            option_count,
        },
        selected_opt,
    )
}

fn write_options_html(store: &NodeStore, row: &SelectRef<'_>, out: &mut String) -> CommittedSelectState {
    let (state, selected_opt) = resolve_select_state(store, row);
    if state.has_placeholder {
        out.push_str("<option value=\"\" disabled hidden selected>");
        push_text_escaped(row.placeholder(), out);
        out.push_str("</option>");
    }
    if let Some(view) = read_select_options(store, row.options()) {
        for (i, opt) in view.iter().enumerate() {
            out.push_str("<option");
            write_attr("value", opt.value, out);
            if opt.disabled {
                out.push_str(" disabled");
            }
            if selected_opt == Some(i) {
                out.push_str(" selected");
            }
            out.push('>');
            push_text_escaped(opt.label, out);
            out.push_str("</option>");
        }
    }
    state
}

#[cfg(target_arch = "wasm32")]
fn sync_select_idl_props(el: &web_sys::Element, dom_selected_index: i32, disabled: bool) {
    use wasm_bindgen::JsCast;
    if let Some(sel) = el.dyn_ref::<web_sys::HtmlSelectElement>() {
        if sel.selected_index() != dom_selected_index {
            sel.set_selected_index(dom_selected_index);
        }
        if sel.disabled() != disabled {
            sel.set_disabled(disabled);
        }
    }
}

/// [`WebTableSystem`] plugin for [`Select`] (`nv.select`).
#[derive(Debug, Default, Clone)]
pub struct SelectWebSystem {
    committed_states: Arc<Mutex<HashMap<NodeId, CommittedSelectState>>>,
}

impl SelectWebSystem {
    /// Creates a new [`SelectWebSystem`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mounted standalone `<select>` nodes tracked for lazy `wasm32` root
    /// `change` listener attachment and controlled drift snapback.
    #[inline]
    pub fn active_select_count(&self) -> usize {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Returns the last Rust-committed DOM `selectedIndex` for standalone `<select>` `node`.
    #[inline]
    pub fn committed_dom_index(&self, node: NodeId) -> Option<i32> {
        self.committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&node)
            .map(|s| s.dom_selected_index)
    }

    fn record_committed_state(&self, node: NodeId, state: CommittedSelectState) -> bool {
        let mut map = self
            .committed_states
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(node, state).is_none()
    }
}

impl WebTableSystem for SelectWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Select::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        110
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
        TableSet(Accessibility::slot().bit() | Interaction::slot().bit())
    }

    #[inline]
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        (!has_visual_children(store, node)).then_some("select")
    }

    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        tag: &str,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Select>(node) else {
            return;
        };
        let core = CoreSelectAttrs::resolve(store, node, row.disabled());
        let is_select = tag.eq_ignore_ascii_case("select");

        if is_select {
            if !core.disabled && row.disabled() {
                out.push_str(" disabled");
            }
        } else if !core.role {
            write_attr("role", "combobox", out);
        }
        if !core.disabled && row.disabled() {
            write_attr("aria-disabled", "true", out);
        }
        let label = row.label();
        if !core.label && !label.is_empty() {
            write_attr("aria-label", label, out);
        }
        write_attr("data-nv-select", "", out);
        if core.effective_disabled {
            write_attr("data-nv-select-disabled", "true", out);
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
        if has_visual_children(store, node) {
            return false;
        }
        let Some(row) = store.try_row::<Select>(node) else {
            return false;
        };
        let _ = write_options_html(store, &row, out);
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
        let Some(row) = store.try_row::<Select>(node) else {
            return;
        };
        if let Some(tint) = row.tint() {
            let mut decls = String::with_capacity(64);
            decls.push_str("--nv-select-tint:");
            ColorRgba::from(tint).write_css(&mut decls);
            decls.push_str(";accent-color:var(--nv-select-tint);");
            out.push_hashed_base_class_rule("nv-slc-", decls);
        }
        out.push_base_class_rule(SELECT_BASE_CLASS, SELECT_BASE_CSS);
        if row.disabled()
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            out.push_base_class_rule(SELECT_DISABLED_CLASS, SELECT_DISABLED_CSS);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Select>(node) else {
            return;
        };
        let disabled = row.disabled();
        let core = CoreSelectAttrs::resolve(store, node, disabled);
        let is_select = ctx.resolved_tag(store, node).eq_ignore_ascii_case("select");

        let committed = is_select.then(|| resolve_select_state(store, &row).0);
        let is_new_select = match committed {
            Some(st) => self.record_committed_state(node, st),
            None => {
                self.committed_states
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&node);
                false
            }
        };
        let watched_only = dirty_words == 0 && !ctx.is_retagged();
        let sync_all = ctx.is_retagged() || dirty_words == u32::MAX || is_new_select;

        if sync_all || watched_only {
            ctx.set_attr(node, "data-nv-select", "");
            if is_select {
                ctx.sync_fallback_attr(node, "role", core.role, None);
            } else {
                ctx.sync_fallback_attr(node, "role", core.role, Some("combobox"));
                ctx.clear_inner_html(node);
            }
        }

        if is_select && (sync_all || watched_only || (dirty_words & SELECT_OPTIONS_MASK) != 0) {
            let mut options_html = String::new();
            let _ = write_options_html(store, &row, &mut options_html);
            ctx.set_inner_html(node, options_html);
        }

        if sync_all || watched_only || (dirty_words & SELECT_DISABLED_MASK) != 0 {
            if is_select {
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
                ctx.set_attr(node, "data-nv-select-disabled", "true");
            } else {
                ctx.remove_attr(node, "data-nv-select-disabled");
            }
        }

        if sync_all || watched_only || (dirty_words & SELECT_LABEL_MASK) != 0 {
            let label = row.label();
            ctx.sync_fallback_attr(
                node,
                "aria-label",
                core.label,
                (!label.is_empty()).then_some(label),
            );
        }

        #[cfg(target_arch = "wasm32")]
        if let Some(st) = committed
            && (sync_all
                || watched_only
                || (dirty_words & (SELECT_OPTIONS_MASK | SELECT_DISABLED_MASK)) != 0)
            && let Some(el) = ctx.live_element
        {
            sync_select_idl_props(el, st.dom_selected_index, core.effective_disabled);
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
        let has_active = !self
            .committed_states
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

        let r = ctx.root.clone();
        let sinks = ctx.sinks.clone();
        let committed = Arc::clone(&self.committed_states);
        ctx.on_root("change", false, move |ev| {
            use wasm_bindgen::JsCast;
            let Some(el) = nativeview_backend_web::target_to_element(ev.target()) else {
                return;
            };
            if !el.has_attribute("data-nv-select") {
                return;
            }
            let Some(sel) = el.dyn_ref::<web_sys::HtmlSelectElement>() else {
                return;
            };
            let chain = nativeview_backend_web::collect_ancestors(&el, &r);
            let Some(&(target_id, _)) = chain.first() else {
                return;
            };
            let snap_to_committed = |sel: &web_sys::HtmlSelectElement| {
                if let Some(expected) = committed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&target_id)
                    .copied()
                    && sel.selected_index() != expected.dom_selected_index
                {
                    sel.set_selected_index(expected.dom_selected_index);
                }
            };
            if sel.disabled() {
                snap_to_committed(sel);
                return;
            }
            let Some(state) = committed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&target_id)
                .copied()
            else {
                return;
            };
            let listener = sinks
                .find(&chain, |st, n| st.listens::<Select>(n, SelectEvent::Change))
                .map(|&(id, _)| id);
            let mapped = map_dom_select_index(
                sel.selected_index(),
                state.has_placeholder,
                state.option_count,
            );
            if let (Some(id), Some(opt_idx)) = (listener, mapped) {
                sinks.emit(|q, sid, ts| q.push_select_change(sid, id, ts, opt_idx));
                snap_to_committed(sel);
            } else {
                snap_to_committed(sel);
            }
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if !should_sync_retagged_select(store, node, &el.tag_name()) {
            self.committed_states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&node);
            return;
        }
        if let Some(row) = store.try_row::<Select>(node) {
            let mut html = String::new();
            let st = write_options_html(store, &row, &mut html);
            self.record_committed_state(node, st);
            el.set_inner_html(&html);
            let disabled = CoreSelectAttrs::resolve(store, node, row.disabled()).effective_disabled;
            sync_select_idl_props(el, st.dom_selected_index, disabled);
        }
    }
}

/// Registers [`SelectWebSystem`] on `registry`.
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(SelectWebSystem::new());
}

#[cfg(test)]
mod tests;
