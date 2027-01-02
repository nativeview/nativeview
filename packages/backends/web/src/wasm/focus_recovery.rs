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
use nativeview_tables::interaction::{conditional_patches, has_conditional_display_none, FocusModality};
use nativeview_engine::semantics::{SemanticStyleOracle, StaticSemanticOracle};
use nativeview_tables::tables::{Interaction, Layout, Visibility, Visual};
use wasm_bindgen::JsCast;

use super::dom::check_visibility;
use crate::key_events::parse_dom_node_id;
use crate::WebBackend;

/// Post-commit [`SemanticStyleOracle`]: the static rows plus the browser's own cascade (`@media`,
/// `@container`, state rules emitted as CSS) read from the committed DOM, which the native style
/// cascade does not run on Web. Only valid after the DOM commit (pre-commit DOM is stale).
pub struct CommittedDomOracle<'a> {
    window: Option<web_sys::Window>,
    live_elements: &'a nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    registry: &'a crate::table::WebTableRegistry,
}

/// Returns `true` only when CSS rules not reflected in `StaticSemanticOracle` (`show_on`,
/// `@media` / `@container` / state-rule `display: none` patches, or plugin `class_tokens`)
/// could make `id` `display: none` in the browser cascade.
///
/// Skipping `window.getComputedStyle(el)` for all other nodes avoids forcing a synchronous
/// full-document style recalculation inside `post_commit_focus_recovery` after every DOM commit.
#[inline]
fn node_may_cascade_display_none(
    store: &NodeStore,
    registry: &crate::table::WebTableRegistry,
    id: NodeId,
) -> bool {
    registry.has_class_tokens(store, id) || has_conditional_display_none(store, id)
}

/// Returns `true` only when CSS rules not reflected in `StaticSemanticOracle` (a conditional patch
/// that `sets` the property, or plugin `class_tokens`) could change a computed property of `id`.
#[inline]
fn may_cascade(
    store: &NodeStore,
    registry: &crate::table::WebTableRegistry,
    id: NodeId,
    sets: impl Fn(nativeview_store::RowPatchView<'_>) -> bool,
) -> bool {
    registry.has_class_tokens(store, id) || conditional_patches(store, id).any(sets)
}

impl CommittedDomOracle<'_> {
    /// The browser's own value of `property` for the element of `id`.
    fn computed(&self, id: NodeId, property: &str) -> Option<String> {
        let element = self.live_elements.get(&id)?;
        self.window.as_ref()?.get_computed_style(element).ok().flatten()?.get_property_value(property).ok()
    }
}

impl SemanticStyleOracle for CommittedDomOracle<'_> {
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        if StaticSemanticOracle.is_display_none(store, id) {
            return true;
        }
        let Some(el) = self.live_elements.get(&id) else {
            return false;
        };
        if el.has_attribute("hidden") || el.has_attribute("inert") {
            return true;
        }
        if !node_may_cascade_display_none(store, self.registry, id) {
            return false;
        }
        self.computed(id, "display").is_some_and(|d| d == "none")
    }

    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        StaticSemanticOracle.is_display_contents(store, id)
    }

    fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
        if may_cascade(store, self.registry, id, |pv| pv.get_prop(Visual::VISIBILITY).is_some())
            && let Some(vis) = self.computed(id, "visibility")
        {
            return match vis.as_str() {
                "hidden" | "collapse" => Visibility::Hidden,
                "visible" => Visibility::Visible,
                _ => StaticSemanticOracle.visibility(store, id),
            };
        }
        StaticSemanticOracle.visibility(store, id)
    }

    fn is_display_inline(&self, store: &NodeStore, id: NodeId) -> bool {
        if may_cascade(store, self.registry, id, |pv| pv.get_prop(Layout::DISPLAY).is_some())
            && let Some(display) = self.computed(id, "display")
        {
            return display == "inline";
        }
        StaticSemanticOracle.is_display_inline(store, id)
    }

    fn opacity(&self, store: &NodeStore, id: NodeId) -> f32 {
        if may_cascade(store, self.registry, id, |pv| pv.get_prop(Visual::OPACITY).is_some())
            && let Some(opacity) = self.computed(id, "opacity").and_then(|o| o.parse().ok())
        {
            return opacity;
        }
        StaticSemanticOracle.opacity(store, id)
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

pub(super) fn active_node_in_surface(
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

/// Whether `el` shows a document of its own. While focus is anywhere in that document, `el` is the
/// `activeElement` of this one, and which element inside has it cannot be seen from here.
#[inline]
fn is_nested_document(el: &web_sys::Element) -> bool {
    el.tag_name().eq_ignore_ascii_case("IFRAME")
}

/// Whether `active_el` is a focusable strict descendant of a live, visible, enabled, non-inert
/// plugin host (`owns_children()`, plugin-owned inner HTML, or pre-hydration SSR `data-nv-html-hash`),
/// a Shadow host (`active_el == host_el`) whose open Shadow DOM holds focus, or a nested document,
/// so focus inside its subtree is preserved across unrelated commits.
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
        has_shadow_focus(host_el) || is_nested_document(host_el)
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
        && !nativeview_engine::semantics::resolve_effective_visibility_hidden(store, oracle, id)
        && !oracle.is_inert(store, id)
}

#[inline]
pub(crate) fn is_dom_focusable(el: &web_sys::Element) -> bool {
    if el.has_attribute("hidden")
        || el.has_attribute("disabled")
        || check_visibility(el) == Some(false)
    {
        return false;
    }
    let tag = el.tag_name();
    ["BUTTON", "INPUT", "TEXTAREA", "SELECT"]
        .iter()
        .any(|t| tag.eq_ignore_ascii_case(t))
        || (tag.eq_ignore_ascii_case("A") && el.has_attribute("href"))
        || el.has_attribute("tabindex")
        || is_nested_document(el)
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

/// Gives focus to what a pointer pressed, as every other host does
/// ([`nativeview_engine::press_focus_target`]): the nearest focusable element from `el` up to
/// `root`. Safari focuses no button and no link on a press. Without this, a dialog they open has
/// nothing to return focus to.
///
/// Changes nothing when the browser moved focus itself, or when a handler of the press put it
/// somewhere else.
pub(crate) fn focus_pressed(el: &web_sys::Element, root: &web_sys::Element) {
    let mut cur = Some(el.clone());
    while let Some(node) = cur {
        if node.has_attribute("data-nv-keep-focus") {
            return;
        }
        if is_dom_focusable(&node) {
            let nowhere = node.owner_document().and_then(|doc| doc.active_element()).is_none_or(|active| {
                !active.is_same_node(Some(&node)) && active.contains(Some(&node))
            });
            if nowhere && let Some(html) = node.dyn_ref::<web_sys::HtmlElement>() {
                let opts = web_sys::FocusOptions::new();
                opts.set_prevent_scroll(true);
                let _ = html.focus_with_options(&opts);
            }
            return;
        }
        if node.is_same_node(Some(root)) {
            return;
        }
        cur = node.parent_element();
    }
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
    if !el.is_connected() || el.has_attribute("hidden") || el.has_attribute("disabled") || el.has_attribute("inert") {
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
}

fn pick_focus_request_winner<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore, oracle: &O, scope_root: NodeId,
    candidates: impl IntoIterator<Item = NodeId>, mut connected: impl FnMut(NodeId) -> bool,
) -> Option<NodeId> {
    candidates.into_iter().filter(|&id| {
        store.try_row::<Interaction>(id).is_some_and(|i| i.focus_request().is_some())
            && is_focusable_node(store, oracle, id) && is_within_subtree(store, id, scope_root) && connected(id)
    }).last()
}

impl WebBackend {
    /// What the browser's cascade says about the nodes of the committed page.
    pub fn committed_styles(&self) -> CommittedDomOracle<'_> {
        CommittedDomOracle { window: web_sys::window(), live_elements: &self.live_elements, registry: self.renderer.registry() }
    }

    /// Drains pending `Interaction::focus_request` candidates through [`CommittedDomOracle`] +
    /// modal scope and focuses the final eligible winner with `prevent_scroll: true`.
    pub(crate) fn flush_pending_focus_requests(&mut self, doc: &web_sys::Document, store: &NodeStore) -> bool {
        if self.pending_focus_request.is_empty() { return false; }
        let oracle = CommittedDomOracle { window: web_sys::window(), live_elements: &self.live_elements, registry: self.renderer.registry() };
        let scope = topmost_open_modal(store, &oracle, &mut self.focus_dfs_scratch).unwrap_or(NodeId::ROOT);
        let live = &self.live_elements;
        pick_focus_request_winner(store, &oracle, scope, self.pending_focus_request.drain(..), |id| live.get(&id).is_some_and(|el| el.is_connected()))
            .is_some_and(|id| focus_dom_node(doc, &self.live_elements, id, true))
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
            registry: self.renderer.registry(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::ColorRgba;
    use nativeview_store::RowPatch;
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{Display, Responsive};
    use nativeview_tables::StylePatchExt;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn committed_dom_oracle_skips_computed_style_unless_node_has_conditional_display_or_visibility() {
        let mut store = NodeStore::new();
        let mut changes = nativeview_store::ChangeSet::default();
        let mut tx = store.tx();
        let plain = tx.create();
        let hover_bg = tx.create();
        let show_on_node = tx.create();
        let media_none = tx.create();
        let hover_vis = tx.create();

        let bg_patch = RowPatch::new().background(ColorRgba::rgba(1, 2, 3, 255));
        tx.edit::<Responsive>(hover_bg).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::state(InteractionState::HOVER), bg_patch),
        ])));

        tx.edit::<Responsive>(show_on_node).show_on_widths(900);

        let none_patch = RowPatch::new().display(Display::None);
        tx.edit::<Responsive>(media_none).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::media(MediaQuery::max_width(600)), none_patch),
        ])));

        let vis_patch = RowPatch::new().visibility(Visibility::Hidden);
        tx.edit::<Responsive>(hover_vis).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::state(InteractionState::HOVER), vis_patch),
        ])));

        tx.set_children(
            NodeId::ROOT,
            &[plain, hover_bg, show_on_node, media_none, hover_vis],
        );
        tx.commit_into(&mut changes);

        let reg = crate::table::WebTableRegistry::new();
        assert!(!node_may_cascade_display_none(&store, &reg, plain));
        assert!(!node_may_cascade_visibility(&store, &reg, plain));
        assert!(!node_may_cascade_display_none(&store, &reg, hover_bg));
        assert!(!node_may_cascade_visibility(&store, &reg, hover_bg));
        assert!(node_may_cascade_display_none(&store, &reg, show_on_node));
        assert!(node_may_cascade_display_none(&store, &reg, media_none));
        assert!(!node_may_cascade_display_none(&store, &reg, hover_vis));
        assert!(node_may_cascade_visibility(&store, &reg, hover_vis));
    }

    #[wasm_bindgen_test]
    fn focus_request_winner_skips_later_ineligible_candidates() {
        use nativeview_tables::tables::{FocusRequestToken, Layout, Overlay, OverlayFlags, OverlayLayer};
        let (mut store, mut changes, mut scratch) = (NodeStore::new(), nativeview_store::ChangeSet::default(), Vec::new());
        let (modal, inside, hidden, disabled, outside) = {
            let mut tx = store.tx();
            let (m, i, h, d, o) = (tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Overlay>(m).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN);
            for n in [i, h, o] { tx.edit::<Interaction>(n).focusable(true).focus_request(FocusRequestToken::A); }
            tx.edit::<Layout>(h).display(Display::None);
            tx.edit::<Interaction>(d).focusable(true).disabled(true).focus_request(FocusRequestToken::A);
            tx.set_children(m, &[i, h, d]); tx.set_children(NodeId::ROOT, &[o, m]);
            tx.commit_into(&mut changes);
            (m, i, h, d, o)
        };
        let scope = topmost_open_modal(&store, &StaticSemanticOracle, &mut scratch).unwrap_or(NodeId::ROOT);
        assert_eq!(scope, modal);
        assert_eq!(pick_focus_request_winner(&store, &StaticSemanticOracle, scope, [inside, hidden, disabled, outside], |_| true), Some(inside));
    }
}
