//! Live `wasm32` DOM pre-removal and post-commit deterministic focus recovery backed by
//! [`nativeview_engine::resolve_focus_recovery`].
//!
//! Focusing a pre-existing surviving sibling **before** `el.remove()` natively preserves
//! `:focus-visible` across Chromium, WebKit, and Gecko. Newly mounted targets, modals, and
//! `autofocus` hand off to the post-Step-8 fallback pass.

use nativeview_engine::{
    is_focusable_node, is_within_subtree, resolve_focus_recovery, snapshot_focus_anchor,
    topmost_open_modal, FocusAnchor, FocusRecoveryResult,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::semantics::{SemanticStyleOracle, StaticSemanticOracle};
use nativeview_tables::tables::Interaction;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::JsCast;

use crate::key_events::parse_dom_node_id;
use crate::WebBackend;

#[wasm_bindgen]
extern "C" {
    /// An `Element` viewed through `checkVisibility()` (not yet in `web-sys`).
    #[wasm_bindgen(extends = web_sys::Element, js_name = Element)]
    type VisibilityElement;
    /// `Element.checkVisibility()`; throws where unsupported.
    #[wasm_bindgen(method, catch, js_name = checkVisibility)]
    fn check_visibility(this: &VisibilityElement) -> Result<bool, wasm_bindgen::JsValue>;
}

/// Whether the browser renders `el` (its own and its ancestors' computed styles); `true` where
/// `checkVisibility()` is unsupported.
#[inline]
fn is_dom_rendered(el: &web_sys::Element) -> bool {
    el.unchecked_ref::<VisibilityElement>().check_visibility().unwrap_or(true)
}

/// Post-commit [`SemanticStyleOracle`]: the static rows plus the browser's own cascade (`@media`,
/// `@container`, state rules emitted as CSS) read from the committed DOM, which the native style
/// cascade does not run on Web. Only valid after the DOM commit (pre-commit DOM is stale).
struct CommittedDomOracle<'a> {
    window: Option<web_sys::Window>,
    live_elements: &'a nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
}

impl SemanticStyleOracle for CommittedDomOracle<'_> {
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        StaticSemanticOracle.is_display_none(store, id)
            || self.window.as_ref().zip(self.live_elements.get(&id)).is_some_and(|(w, el)| {
                w.get_computed_style(el)
                    .ok()
                    .flatten()
                    .and_then(|cs| cs.get_property_value("display").ok())
                    .is_some_and(|d| d == "none")
            })
    }

    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        StaticSemanticOracle.is_display_contents(store, id)
    }

    fn visibility(&self, store: &NodeStore, id: NodeId) -> nativeview_tables::tables::Visibility {
        if let Some((w, el)) = self.window.as_ref().zip(self.live_elements.get(&id))
            && let Some(vis) = w
                .get_computed_style(el)
                .ok()
                .flatten()
                .and_then(|cs| cs.get_property_value("visibility").ok())
        {
            return match vis.as_str() {
                "hidden" | "collapse" => nativeview_tables::tables::Visibility::Hidden,
                "visible" => nativeview_tables::tables::Visibility::Visible,
                _ => StaticSemanticOracle.visibility(store, id),
            };
        }
        StaticSemanticOracle.visibility(store, id)
    }
}

#[inline]
fn is_body_or_html(el: &web_sys::Element) -> bool {
    let tag = el.tag_name();
    tag.eq_ignore_ascii_case("BODY") || tag.eq_ignore_ascii_case("HTML")
}

#[inline]
fn is_dom_text_entry(el: &web_sys::Element) -> bool {
    if el.dyn_ref::<web_sys::HtmlTextAreaElement>().is_some() {
        return true;
    }
    if let Some(inp) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        return crate::key_events::is_text_like_input_type(&inp.type_());
    }
    el.dyn_ref::<web_sys::HtmlElement>()
        .is_some_and(|h| h.is_content_editable())
}

#[inline]
fn dom_node_id(el: &web_sys::Element) -> Option<NodeId> {
    el.get_attribute("data-nv-id").and_then(|raw| parse_dom_node_id(&raw))
}

fn active_node_in_surface(
    doc: &web_sys::Document,
    mount_root: &web_sys::Element,
) -> Option<(NodeId, web_sys::Element, web_sys::Element)> {
    let active = doc.active_element()?;
    // `contains` first: the common unfocused case (`<body>` active) costs one string-free call.
    if !mount_root.contains(Some(&active))
        || is_body_or_html(&active)
        || !crate::events::owned_target(&active, mount_root)
    {
        return None;
    }
    let mut cur = Some(active.clone());
    while let Some(el) = cur {
        let is_root = el.is_same_node(Some(mount_root));
        if !is_root && el.has_attribute(crate::document_host::MOUNT_ROOT_ATTR) {
            return None;
        }
        if let Some(id) = dom_node_id(&el) {
            return Some((id, el, active));
        }
        if is_root {
            break;
        }
        cur = el.parent_element();
    }
    None
}

#[inline]
fn has_shadow_focus(host_el: &web_sys::Element) -> bool {
    let mut cur = host_el.shadow_root().and_then(|sr| sr.active_element());
    while let Some(active) = cur {
        if is_dom_focusable(&active) {
            return true;
        }
        cur = active.shadow_root().and_then(|sr| sr.active_element());
    }
    false
}

/// Whether `active_el` is a focusable strict descendant of a live, visible, enabled, non-inert
/// plugin host (`owns_children()`, plugin-owned inner HTML, or pre-hydration SSR `data-nv-html-hash`),
/// or a Shadow host (`active_el == host_el`) whose open Shadow DOM holds focus, so focus inside its
/// subtree is preserved across unrelated commits.
#[inline]
fn is_plugin_owned_focus_host<O: SemanticStyleOracle + ?Sized>(
    r: &crate::table_system::WebStoreRenderer,
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    host_el: &web_sys::Element,
    active_el: &web_sys::Element,
) -> bool {
    let owned_focus = if active_el.is_same_node(Some(host_el)) {
        has_shadow_focus(host_el)
    } else {
        is_dom_focusable(active_el)
            && (r.registry().owns_children(store, id)
                || r.plugin_inner_html(id).is_some()
                || r.dom_shadow.ssr_inner_hash(id).is_some())
    };
    owned_focus
        && store.is_connected(id)
        && !oracle.is_subtree_display_none(store, id)
        && !nativeview_engine::is_subtree_closed_overlay(store, id)
        && !nativeview_engine::is_subtree_disabled(store, id)
        && !nativeview_tables::semantics::resolve_effective_visibility_hidden(store, oracle, id)
        && !oracle.is_inert(store, id)
}

#[inline]
pub(crate) fn is_dom_focusable(el: &web_sys::Element) -> bool {
    if el.has_attribute("hidden") || el.has_attribute("disabled") || !is_dom_rendered(el) {
        return false;
    }
    let tag = el.tag_name();
    ["BUTTON", "INPUT", "TEXTAREA", "SELECT"]
        .iter()
        .any(|t| tag.eq_ignore_ascii_case(t))
        || (tag.eq_ignore_ascii_case("A") && el.has_attribute("href"))
        || el.has_attribute("tabindex")
        || el.dyn_ref::<web_sys::HtmlElement>().is_some_and(|h| h.is_content_editable())
}

/// Returns `true` when `el` or any ancestor strictly inside `keeper` is DOM-focusable, matching
/// native [`nativeview_engine::press_focus_target`].
pub(crate) fn has_focusable_inside(el: &web_sys::Element, keeper: &web_sys::Element) -> bool {
    let mut cur = Some(el.clone());
    while let Some(node) = cur {
        if node.is_same_node(Some(keeper)) {
            return false;
        }
        if is_dom_focusable(&node) {
            return true;
        }
        cur = node.parent_element();
    }
    false
}

#[inline]
fn is_sibling_candidate_focusable(store: &NodeStore, sid: NodeId, el: &web_sys::Element) -> bool {
    if store.is_live(sid) {
        is_focusable_node(store, &StaticSemanticOracle, sid)
    } else {
        is_dom_focusable(el)
    }
}

/// Captures `active_el`'s nearest focusable sibling IDs and ancestor `(parent, child_index)` trail
/// from the STILL-CONNECTED pre-removal DOM so unmount recovery works even when focus moved via
/// Tab or click without an intervening Rust commit.
fn snapshot_pre_removal_dom_anchor(
    store: &NodeStore,
    host_el: &web_sys::Element,
    was_text_entry: bool,
    mount_root: &web_sys::Element,
    active_id: NodeId,
    anchor: &mut FocusAnchor,
    modality: FocusModality,
) {
    anchor.focused = Some(active_id);
    anchor.modality = modality;
    anchor.prev_sibling = None;
    anchor.next_sibling = None;
    anchor.trail.clear();
    anchor.was_text_entry = was_text_entry;

    let mut cur = host_el.clone();
    for depth in 0..nativeview_layout::MAX_TREE_DEPTH {
        if cur.is_same_node(Some(mount_root)) {
            break;
        }
        let Some(parent_el) = cur.parent_element() else {
            break;
        };
        // Count preceding sibling elements with `data-nv-id` to match `NodeStore::children`.
        let mut idx = 0usize;
        let mut prev_sib = cur.previous_element_sibling();
        while let Some(s) = prev_sib {
            if let Some(sid) = dom_node_id(&s) {
                if depth == 0
                    && anchor.prev_sibling.is_none()
                    && is_sibling_candidate_focusable(store, sid, &s)
                {
                    anchor.prev_sibling = Some(sid);
                }
                idx += 1;
            }
            prev_sib = s.previous_element_sibling();
        }
        if depth == 0 {
            let mut next_sib = cur.next_element_sibling();
            while let Some(s) = next_sib {
                if let Some(sid) = dom_node_id(&s) && is_sibling_candidate_focusable(store, sid, &s)
                {
                    anchor.next_sibling = Some(sid);
                    break;
                }
                next_sib = s.next_element_sibling();
            }
        }
        if let Some(pid) = dom_node_id(&parent_el) {
            anchor.trail.push((pid, idx));
        }
        cur = parent_el;
    }
}

pub(crate) fn focus_dom_node(
    doc: &web_sys::Document,
    live_elements: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    target: NodeId,
    prevent_scroll: bool,
) -> bool {
    let Some(el) = live_elements.get(&target) else {
        return false;
    };
    if !el.is_connected() || el.has_attribute("hidden") || el.has_attribute("disabled") {
        return false;
    }
    let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() else {
        return false;
    };
    if prevent_scroll {
        let opts = web_sys::FocusOptions::new();
        opts.set_prevent_scroll(true);
        let _ = html_el.focus_with_options(&opts);
    } else {
        let _ = html_el.focus();
    }
    doc.active_element()
        .is_some_and(|active| active.is_same_node(Some(el)))
}

/// Snapshot returned by [`WebBackend::pre_commit_focus_recovery`] so the post-Step-8 pass only
/// recovers focus when an element was actually focused before this commit or a modal transitioned
/// (never resurrecting stale focus after a user intentionally clicked empty space to blur).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PreCommitFocusState {
    pub deferred_target: Option<NodeId>,
    pub had_active: bool,
    pub prev_modal: Option<NodeId>,
}

impl WebBackend {
    /// Runs BEFORE Step 1 (`el.remove()`): snapshots pre-removal DOM ancestry for the focused
    /// element and immediately focuses a pre-existing surviving recovery target so Chromium/WebKit/
    /// Gecko natively preserve `:focus-visible`. Returns state for the post-Step-8 fallback pass.
    pub(crate) fn pre_commit_focus_recovery(
        &mut self,
        doc: &web_sys::Document,
        mount_root: &web_sys::Element,
        store: &NodeStore,
    ) -> PreCommitFocusState {
        let prev_modal = self.focus_anchor.active_modal;
        let new_modal =
            topmost_open_modal(store, &StaticSemanticOracle, &mut self.focus_dfs_scratch);
        let active = active_node_in_surface(doc, mount_root);
        let had_active = active.is_some();

        if let Some((active_id, ref host_el, ref active_el)) = active {
            let was_text_entry = is_dom_text_entry(active_el);
            if !was_text_entry {
                self.last_input_modality = if active_el.matches(":focus-visible").unwrap_or(false) {
                    FocusModality::Keyboard
                } else {
                    FocusModality::Pointer
                };
            }
            snapshot_pre_removal_dom_anchor(
                store,
                host_el,
                was_text_entry,
                mount_root,
                active_id,
                &mut self.focus_anchor,
                self.last_input_modality,
            );
            self.focus_anchor.active_modal = prev_modal;
        } else if new_modal == prev_modal {
            // User already blurred to `document.body` before this commit began — clear stale
            // focus anchor (preserving `modal_stack` and `active_modal`).
            self.focus_anchor.focused = None;
            self.focus_anchor.prev_sibling = None;
            self.focus_anchor.next_sibling = None;
            self.focus_anchor.trail.clear();
        }

        let mut state = PreCommitFocusState {
            deferred_target: None,
            had_active,
            prev_modal,
        };
        // Modal open/close transitions wait for Step 8 (`showModal()` / `close()` / `autofocus`);
        // `resolve_focus_recovery` exclusively owns `modal_stack` push/unwind so there is zero
        // double-push or nested-modal close stack corruption.
        let Some((active_id, ref host_el, ref active_el)) = active else {
            return state;
        };
        if new_modal != prev_modal
            || is_focusable_node(store, &StaticSemanticOracle, active_id)
            || is_plugin_owned_focus_host(
                &self.renderer,
                store,
                &StaticSemanticOracle,
                active_id,
                host_el,
                active_el,
            )
        {
            return state;
        }

        state.deferred_target = match resolve_focus_recovery(
            store,
            &StaticSemanticOracle,
            &mut self.focus_anchor,
            self.last_input_modality,
            Some(active_id),
            None,
            &mut self.focus_dfs_scratch,
        ) {
            FocusRecoveryResult::Moved { next, .. } => {
                let can_focus_now = store.is_live(next)
                    && !StaticSemanticOracle.is_subtree_display_none(store, next)
                    && !store.try_row::<Interaction>(next).is_some_and(|i| i.disabled())
                    && focus_dom_node(doc, &self.live_elements, next, true);
                if can_focus_now { None } else { Some(next) }
            }
            _ => None,
        };
        state
    }

    /// Runs AFTER Step 8 (`sync_connected_plugins`, `sync_roving_tabindex_focus`, `autofocus`):
    /// completes deferred recovery, modal entry/exit focus restoration, and refreshes `focus_anchor`.
    pub(crate) fn post_commit_focus_recovery(
        &mut self,
        doc: &web_sys::Document,
        mount_root: &web_sys::Element,
        store: &NodeStore,
        pre: PreCommitFocusState,
        autofocus_moved: bool,
    ) {
        // The DOM is committed: judge display with the browser's cascade.
        let oracle = CommittedDomOracle {
            window: web_sys::window(),
            live_elements: &self.live_elements,
        };
        let new_modal = topmost_open_modal(store, &oracle, &mut self.focus_dfs_scratch);
        let scope_root = new_modal.unwrap_or(NodeId::ROOT);
        let modal_changed = pre.prev_modal != new_modal;

        if modal_changed {
            // Always run `resolve_focus_recovery` on modal transitions so `FocusAnchor::modal_stack`
            // records/unwinds return targets even when `autofocus` or native `showModal()` already
            // placed DOM focus inside the new modal.
            let active = active_node_in_surface(doc, mount_root);
            let cur_id = active.as_ref().map(|&(id, ..)| id);
            if let FocusRecoveryResult::Moved { next, .. } = resolve_focus_recovery(
                store, &oracle, &mut self.focus_anchor, self.last_input_modality,
                cur_id, None, &mut self.focus_dfs_scratch,
            ) && !autofocus_moved
            {
                let _ = focus_dom_node(doc, &self.live_elements, next, true);
            }
        } else if !autofocus_moved && pre.had_active {
            let active = active_node_in_surface(doc, mount_root);
            let active_valid = active.as_ref().is_some_and(|&(id, ref host_el, ref active_el)| {
                active_el.is_connected()
                    && host_el.is_connected()
                    && (is_focusable_node(store, &oracle, id)
                        || is_plugin_owned_focus_host(&self.renderer, store, &oracle, id, host_el, active_el))
                    && is_within_subtree(store, id, scope_root)
            });

            if !active_valid {
                if let Some(target) = pre.deferred_target
                    && is_focusable_node(store, &oracle, target)
                    && is_within_subtree(store, target, scope_root)
                    && focus_dom_node(doc, &self.live_elements, target, true)
                {
                    // Deferred target focused successfully.
                } else if self.focus_anchor.focused.is_some() {
                    let cur_id = active.as_ref().map(|&(id, ..)| id);
                    match resolve_focus_recovery(
                        store, &oracle, &mut self.focus_anchor, self.last_input_modality,
                        cur_id, None, &mut self.focus_dfs_scratch,
                    ) {
                        FocusRecoveryResult::Moved { next, .. } => {
                            let _ = focus_dom_node(doc, &self.live_elements, next, true);
                        }
                        FocusRecoveryResult::Unchanged => {
                            // Step-5 DOM reordering (`insertBefore`) can drop `activeElement` to
                            // `<body>` even though `focus_anchor.focused` remained live & focusable.
                            if active.is_none()
                                && let Some(expected) = self.focus_anchor.focused
                                && is_focusable_node(store, &oracle, expected)
                                && is_within_subtree(store, expected, scope_root)
                            {
                                let _ = focus_dom_node(doc, &self.live_elements, expected, true);
                            }
                        }
                        FocusRecoveryResult::Cleared { .. } => {}
                    }
                }
            }
        }

        let final_active = active_node_in_surface(doc, mount_root).map(|(id, ..)| id);
        snapshot_focus_anchor(
            store, &oracle, &mut self.focus_anchor, final_active,
            self.last_input_modality, &mut self.focus_dfs_scratch,
        );
    }
}
