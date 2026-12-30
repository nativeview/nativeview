//! Pure, zero-allocation focusability, modal-overlay, and subtree query helpers over `&NodeStore`.

use nativeview_abi::NodeId;
use nativeview_store::NodeStore;
use crate::semantics::{SemanticStyleOracle, resolve_effective_visibility_hidden};
pub use crate::semantics::{
    is_open_modal, is_subtree_closed_overlay, is_subtree_disabled, is_subtree_inert,
    is_subtree_until_found, is_within_subtree, topmost_open_modal,
};
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Interaction, Overlay, OverlayFlags};

pub(crate) use nativeview_store::MAX_TREE_DEPTH;

/// Returns `true` when `id` is a live text-entry / text-key-capturing control
/// (`Interaction::captures_text_keys`).
#[inline]
pub fn is_text_entry_node(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id)
        && store
            .try_row::<Interaction>(id)
            .is_some_and(|i| i.captures_text_keys())
}

/// Returns `true` when `id` is a live, connected, enabled, non-inert control that handles its own
/// `Enter`/`Space` keyboard activation (`Button`, `Link`, `Switch`, `Checkbox`, `Radio`, `Tab`,
/// `MenuItem`, `Option`, `TreeItem`, `ComboBox`, or any node listening for `InteractionEvent::Press`).
#[inline]
pub fn is_interactive_activation_target(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_live(id)
        || !store.is_connected(id)
        || is_subtree_disabled(store, id)
        || is_subtree_inert(store, id)
    {
        return false;
    }
    let has_role = store
        .try_row::<Accessibility>(id)
        .and_then(|a| a.role())
        .is_some_and(|r| {
            matches!(
                r,
                AriaRole::Button
                    | AriaRole::Link
                    | AriaRole::Switch
                    | AriaRole::Checkbox
                    | AriaRole::Radio
                    | AriaRole::Tab
                    | AriaRole::MenuItem
                    | AriaRole::Option
                    | AriaRole::TreeItem
                    | AriaRole::ComboBox
            )
        });
    has_role
        || store
            .try_row::<Interaction>(id)
            .is_some_and(|i| i.listeners().contains(nativeview_abi::InteractionEvent::Press))
}

/// Focus target of a primary press on `hit` for every host that moves focus on press: the
/// nearest focusable ancestor-or-self (`None` blurs), or `current` unchanged when the walk reaches
/// an `Interaction::keep_focus_on_press` node first (HTML `mousedown` `preventDefault`). The keeper
/// itself never takes focus, so a focusable toolbar button that keeps focus on press leaves the
/// caret and native selection in the editor (the Web host's `has_focusable_inside` rule).
pub fn press_focus_target<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    hit: Option<NodeId>,
    current: Option<NodeId>,
) -> Option<NodeId> {
    let mut cur = hit?;
    for _ in 0..MAX_TREE_DEPTH {
        if store
            .try_row::<Interaction>(cur)
            .is_some_and(|i| i.keep_focus_on_press())
        {
            return current;
        }
        if is_focusable_node(store, oracle, cur) {
            return Some(cur);
        }
        match store.parent(cur) {
            Some(p) if p != cur => cur = p,
            _ => return None,
        }
    }
    None
}

/// Returns `true` when `id` or any ancestor has `Accessibility::hidden == true`.
#[inline]
pub fn is_subtree_aria_hidden(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if store
            .try_row::<Accessibility>(nid)
            .is_some_and(|a| a.hidden())
        {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Returns `true` when `id` is live, connected, not inert under an open modal, not inside a
/// closed overlay, not effectively `display: none` or `visibility: hidden` (honoring CSS
/// `visibility: visible` descendant overrides), and not `aria-hidden`.
#[inline]
pub fn is_a11y_target_reachable<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    store.is_connected(id)
        && !oracle.is_inert(store, id)
        && !oracle.is_subtree_display_none(store, id)
        && !is_subtree_closed_overlay(store, id)
        && !is_subtree_until_found(store, id)
        && !resolve_effective_visibility_hidden(store, oracle, id)
        && !is_subtree_aria_hidden(store, id)
}

/// Returns `true` when `id` is live and focusable itself ([`is_focusable_self`], tested first: it
/// is O(1) and rejects almost every node), displayed (per `oracle`: cascaded `@media` /
/// `@container` / state `display` on native scenes, static rows where the platform applies CSS),
/// enabled, inside no closed overlay, not `visibility: hidden` (CSS-inherited) and not inert under
/// the topmost modal ([`SemanticStyleOracle::is_inert`]). The one focusability rule: engine focus
/// moves and the runtime's `focusable` scene fact both read it.
#[inline]
pub fn is_focusable_node<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    store.is_connected(id)
        && is_focusable_self(store, id)
        && !oracle.is_subtree_display_none(store, id)
        && !is_subtree_closed_overlay(store, id)
        && !is_subtree_disabled(store, id)
        && !is_subtree_until_found(store, id)
        && !resolve_effective_visibility_hidden(store, oracle, id)
        && !oracle.is_inert(store, id)
}

/// Whether live `id` is itself a focus target (text entry, `focusable`, a `tab_index`, focus
/// listeners, or the `button` role, which every platform presents as a focusable control: the
/// Web backend renders it as a native `<button>`), without the O(depth) ancestor checks of
/// [`is_focusable_node`]: for callers that already pruned `display: none`, closed-overlay and
/// disabled nodes and their subtrees (the [`first_matching_in_subtree`] DFS, tab-order walks).
#[inline]
pub fn is_focusable_self(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_live(id) {
        return false;
    }
    if is_text_entry_node(store, id) {
        return true;
    }
    store.try_row::<Interaction>(id).is_some_and(|i| {
        let l = i.listeners();
        i.focusable()
            || i.tab_index().is_some()
            || l.contains(nativeview_abi::InteractionEvent::Focus)
            || l.contains(nativeview_abi::InteractionEvent::Blur)
    }) || store
        .try_row::<Accessibility>(id)
        .is_some_and(|a| a.role() == Some(AriaRole::Button))
}

/// Returns `true` when `id` is a composite roving-focus group (`Interaction::roving_focus_group`
/// or a composite ARIA widget role).
#[inline]
pub fn is_composite_aria_group(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.roving_focus_group())
        || store
            .try_row::<Accessibility>(id)
            .and_then(|a| a.role())
            .is_some_and(|r| {
                matches!(
                    r,
                    AriaRole::TabList
                        | AriaRole::Menu
                        | AriaRole::RadioGroup
                        | AriaRole::ListBox
                        | AriaRole::Grid
                        | AriaRole::Tree
                )
            })
}

/// Finds the first node inside `root`'s subtree matching `predicate` in document pre-order,
/// pruning dead, `display: none` (per `oracle`), closed-overlay and disabled subtrees, and
/// skipping `visibility: hidden` (CSS-inherited, descending so `visibility: visible` children are
/// still reached) and inert nodes, so the predicate only judges the node itself (e.g.
/// [`is_focusable_self`]). Zero heap allocations.
pub fn first_matching_in_subtree<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
    mut predicate: impl FnMut(&NodeStore, NodeId) -> bool,
) -> Option<NodeId> {
    dfs_scratch.clear();
    if !store.is_live(root)
        || oracle.is_subtree_display_none(store, root)
        || is_subtree_closed_overlay(store, root)
        || is_subtree_disabled(store, root)
        || is_subtree_inert(store, root)
        || is_subtree_until_found(store, root)
    {
        return None;
    }
    let root_hidden = resolve_effective_visibility_hidden(store, oracle, root);
    if !root_hidden && !oracle.is_inert(store, root) && predicate(store, root) {
        return Some(root);
    }
    let mut stack = [(NodeId::NULL, 0usize, false); MAX_TREE_DEPTH];
    let mut sp = 0usize;
    if !store.children(root).is_empty() {
        stack[0] = (root, 0, root_hidden);
        sp = 1;
    }
    while sp > 0 {
        let (parent, child_idx, parent_hidden) = stack[sp - 1];
        let children = store.children(parent);
        if child_idx >= children.len() {
            sp -= 1;
            continue;
        }
        stack[sp - 1].1 = child_idx + 1;
        let cur = children[child_idx];
        if !store.is_live(cur)
            || oracle.is_display_none(store, cur)
            || store
                .try_row::<Overlay>(cur)
                .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
            || store
                .try_row::<Interaction>(cur)
                .is_some_and(|i| i.disabled() || i.inert())
            || store
                .try_row::<Accessibility>(cur)
                .is_some_and(|a| a.until_found())
        {
            continue;
        }
        let eff_hidden = oracle.visibility(store, cur).resolve(parent_hidden);
        if !eff_hidden && !oracle.is_inert(store, cur) && predicate(store, cur) {
            return Some(cur);
        }
        if !store.children(cur).is_empty() && sp < MAX_TREE_DEPTH {
            stack[sp] = (cur, 0, eff_hidden);
            sp += 1;
        }
    }
    None
}

/// Returns the first focusable node in `root`'s subtree in document order, skipping hidden or inert branches.
#[inline]
pub fn first_focusable_in_subtree<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    first_matching_in_subtree(store, oracle, root, dfs_scratch, is_focusable_self)
}

/// [`is_focusable_self`] without a negative `tab_index` (same pruned-DFS contract).
#[inline]
pub fn is_tabbable_self(store: &NodeStore, id: NodeId) -> bool {
    is_focusable_self(store, id)
        && store
            .try_row::<Interaction>(id)
            .and_then(|i| i.tab_index())
            .is_none_or(|ti| ti >= 0)
}

/// Returns `id`'s DOM `DebugId::id`, falling back to `DebugId::test_id`, or `None` when unset.
#[inline]
pub fn node_focus_label(store: &NodeStore, id: NodeId) -> Option<&str> {
    let dbg = store.try_row::<DebugId>(id)?;
    let dom = dbg.id();
    if !dom.is_empty() {
        return Some(dom);
    }
    let tid = dbg.test_id();
    (!tid.is_empty()).then_some(tid)
}

/// Returns the authored DOM `id` (`DebugId::id`) of `id`, ignoring `test_id` so ARIA IDREFs
/// (`aria-controls`, `aria-labelledby`) never publish non-DOM identifiers.
#[inline]
pub fn node_authored_dom_id(store: &NodeStore, id: NodeId) -> Option<&str> {
    let dbg = store.try_row::<DebugId>(id)?;
    let dom_id = dbg.id();
    (!dom_id.is_empty()).then_some(dom_id)
}

/// Finds the first live connected node matching `label` by `DebugId::id` or `DebugId::test_id`.
pub fn find_node_by_focus_label(store: &NodeStore, label: &str) -> Option<NodeId> {
    if label.is_empty() {
        return None;
    }
    store.live_nodes().find(|&id| {
        store.is_connected(id) && node_focus_label(store, id) == Some(label)
    })
}

/// Zero-allocation stable sort by ascending `tab_index` (reusing `scratch` when `len > 32`).
/// Shared by `nativeview_layout::TabOrderPolicy` and `nativeview_primitives::FocusTrap`.
pub fn stable_sort_positive_tab_index(buf: &mut [(i16, NodeId)], scratch: &mut Vec<(i16, NodeId)>) {
    let n = buf.len();
    if n <= 1 {
        return;
    }
    if n <= 32 {
        for i in 1..n {
            let key = buf[i];
            let mut j = i;
            while j > 0 && buf[j - 1].0 > key.0 {
                buf[j] = buf[j - 1];
                j -= 1;
            }
            buf[j] = key;
        }
        return;
    }
    scratch.clear();
    scratch.resize(n, (0, NodeId::NULL));
    let mut width = 1usize;
    let mut src_is_buf = true;
    type TabEntry = (i16, NodeId);
    while width < n {
        let (src, dst): (&[TabEntry], &mut [TabEntry]) = if src_is_buf {
            (buf, scratch.as_mut_slice())
        } else {
            (scratch.as_slice(), buf)
        };
        let mut left = 0usize;
        while left < n {
            let mid = (left + width).min(n);
            let right = (left + 2 * width).min(n);
            let (mut i, mut j, mut k) = (left, mid, left);
            while i < mid && j < right {
                if src[i].0 <= src[j].0 {
                    dst[k] = src[i];
                    i += 1;
                } else {
                    dst[k] = src[j];
                    j += 1;
                }
                k += 1;
            }
            if i < mid {
                dst[k..k + (mid - i)].copy_from_slice(&src[i..mid]);
            } else if j < right {
                dst[k..k + (right - j)].copy_from_slice(&src[j..right]);
            }
            left = right;
        }
        src_is_buf = !src_is_buf;
        width *= 2;
    }
    if !src_is_buf {
        buf.copy_from_slice(&scratch[..n]);
    }
}

/// Collects all tabbable (`tab_index >= 0` or default) descendants of `root` in HTML sequential
/// tab order (global positive `tab_index` stable-sorted ascending, followed by document-order
/// natural `tab_index == 0` / default nodes), pruning `display: none`, closed overlays, disabled,
/// `inert`, and `until-found` subtrees and honoring CSS-inherited `visibility`.
///
/// Mirrors `nativeview_layout::TabOrderPolicy` with zero heap allocations once buffers are warm.
pub fn collect_subtree_tab_order<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    root: NodeId,
    positive: &mut Vec<(i16, NodeId)>,
    positive_scratch: &mut Vec<(i16, NodeId)>,
    natural: &mut Vec<NodeId>,
) {
    positive.clear();
    natural.clear();
    if !store.is_live(root)
        || oracle.is_subtree_display_none(store, root)
        || is_subtree_closed_overlay(store, root)
        || is_subtree_disabled(store, root)
        || is_subtree_inert(store, root)
        || is_subtree_until_found(store, root)
    {
        return;
    }
    let root_hidden = resolve_effective_visibility_hidden(store, oracle, root);
    let mut stack = [(NodeId::NULL, 0usize, false); MAX_TREE_DEPTH];
    let mut sp = 0usize;
    if !store.children(root).is_empty() {
        stack[0] = (root, 0, root_hidden);
        sp = 1;
    }
    while sp > 0 {
        let (parent, child_idx, parent_hidden) = stack[sp - 1];
        let children = store.children(parent);
        if child_idx >= children.len() {
            sp -= 1;
            continue;
        }
        stack[sp - 1].1 = child_idx + 1;
        let cur = children[child_idx];
        if !store.is_live(cur)
            || oracle.is_display_none(store, cur)
            || store
                .try_row::<Overlay>(cur)
                .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
            || store
                .try_row::<Interaction>(cur)
                .is_some_and(|i| i.disabled() || i.inert())
            || store
                .try_row::<Accessibility>(cur)
                .is_some_and(|a| a.until_found())
        {
            continue;
        }
        let eff_hidden = oracle.visibility(store, cur).resolve(parent_hidden);
        if !eff_hidden && !oracle.is_inert(store, cur) && is_focusable_self(store, cur) {
            match store.try_row::<Interaction>(cur).and_then(|i| i.tab_index()) {
                Some(ti) if ti < 0 => {}
                Some(ti) if ti > 0 => positive.push((ti, cur)),
                _ => natural.push(cur),
            }
        }
        if !store.children(cur).is_empty() && sp < MAX_TREE_DEPTH {
            stack[sp] = (cur, 0, eff_hidden);
            sp += 1;
        }
    }
    stable_sort_positive_tab_index(positive, positive_scratch);
}

/// The element of `root`'s subtree that has `autofocus`. The one around the others, `root` itself, only if no other has it: so a
/// dialog can keep the focus instead of its first field, and a field in it can still ask for it.
pub fn autofocus_in_subtree<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    let asks = |s: &NodeStore, id| {
        is_focusable_self(s, id) && s.try_row::<Interaction>(id).is_some_and(|i| i.autofocus())
    };
    first_matching_in_subtree(store, oracle, root, dfs_scratch, |s, id| id != root && asks(s, id))
        .or_else(|| (asks(store, root) && is_focusable_node(store, oracle, root)).then_some(root))
}

/// Picks the initial focus target inside a modal subtree: the element with `autofocus` first ([`autofocus_in_subtree`]), then
/// first tabbable descendant in `TabOrderPolicy` sequential order (lowest positive `tab_index`
/// first, then document order), falling back to first programmatically focusable descendant.
pub fn pick_modal_initial_focus<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    modal_root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    if let Some(auto) = autofocus_in_subtree(store, oracle, modal_root, dfs_scratch) {
        return Some(auto);
    }
    let mut best_pos: Option<(i16, NodeId)> = None;
    let mut first_nat: Option<NodeId> = None;
    let mut first_prog: Option<NodeId> = None;
    let _ = first_matching_in_subtree(store, oracle, modal_root, dfs_scratch, |s, id| {
        if id != modal_root && is_focusable_self(s, id) {
            match s.try_row::<Interaction>(id).and_then(|i| i.tab_index()) {
                Some(ti) if ti > 0 => {
                    if best_pos.is_none_or(|(best_ti, _)| ti < best_ti) {
                        best_pos = Some((ti, id));
                    }
                }
                Some(ti) if ti < 0 => {
                    if first_prog.is_none() {
                        first_prog = Some(id);
                    }
                }
                _ => {
                    if first_nat.is_none() {
                        first_nat = Some(id);
                    }
                }
            }
        }
        false
    });
    best_pos
        .map(|(_, id)| id)
        .or(first_nat)
        .or(first_prog)
        .or_else(|| first_focusable_in_subtree(store, oracle, modal_root, dfs_scratch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interaction_flags_drive_text_entry_and_roving_group_without_capability_tables() {
        let mut store = NodeStore::new();
        let mut changes = nativeview_store::ChangeSet::default();
        let mut tx = store.tx();
        let plain = tx.create();
        let text_host = tx.create();
        let roving = tx.create();
        let tree = tx.create();
        tx.edit::<Interaction>(text_host).captures_text_keys(true);
        tx.edit::<Interaction>(roving).roving_focus_group(true);
        tx.edit::<Accessibility>(tree).role(Some(AriaRole::Tree));
        tx.commit_into(&mut changes);

        assert!(store.try_row::<Interaction>(text_host).is_some_and(|i| i.captures_text_keys()));
        assert!(!store.has::<Accessibility>(roving));

        assert!(!is_text_entry_node(&store, plain));
        assert!(is_text_entry_node(&store, text_host));
        assert!(is_focusable_self(&store, text_host));

        assert!(!is_composite_aria_group(&store, plain));
        assert!(is_composite_aria_group(&store, roving));
        assert!(is_composite_aria_group(&store, tree));

        // Dead nodes must return false even if they previously carried the flags.
        let mut tx = store.tx();
        tx.remove(text_host);
        tx.remove(roving);
        tx.commit_into(&mut changes);
        assert!(!is_text_entry_node(&store, text_host));
        assert!(!is_composite_aria_group(&store, roving));
    }

    #[test]
    fn button_role_is_a_focus_target_like_the_native_button_it_renders_as() {
        use crate::semantics::StaticSemanticOracle;

        let mut store = NodeStore::new();
        let mut changes = nativeview_store::ChangeSet::default();
        let mut tx = store.tx();
        let button = tx.create();
        let label = tx.create();
        let pressable_div = tx.create();
        let disabled_button = tx.create();
        let heading = tx.create();
        tx.edit::<Accessibility>(button).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(button).listen(nativeview_abi::InteractionEvent::Press);
        tx.set_children(button, &[label]);
        tx.edit::<Interaction>(pressable_div).listen(nativeview_abi::InteractionEvent::Press);
        tx.edit::<Accessibility>(disabled_button).role(Some(AriaRole::Button));
        tx.edit::<Interaction>(disabled_button).disabled(true);
        tx.edit::<Accessibility>(heading).role(Some(AriaRole::Heading));
        tx.set_children(NodeId::ROOT, &[button, pressable_div, disabled_button, heading]);
        tx.commit_into(&mut changes);

        assert!(is_focusable_self(&store, button));
        assert!(is_tabbable_self(&store, button));
        assert!(is_focusable_node(&store, &StaticSemanticOracle, button));
        // A press on the label focuses the button, as a tap on a `<button>`'s text does on Web.
        assert_eq!(
            press_focus_target(&store, &StaticSemanticOracle, Some(label), None),
            Some(button)
        );
        // A press listener alone is not a focus target (a `<div>` with a click handler).
        assert!(!is_focusable_self(&store, pressable_div));
        assert!(!is_focusable_self(&store, label));
        assert!(!is_focusable_self(&store, heading));
        assert!(is_focusable_self(&store, disabled_button));
        assert!(!is_focusable_node(&store, &StaticSemanticOracle, disabled_button));
    }

    #[test]
    fn detached_live_node_is_not_focusable_until_connected() {
        use crate::semantics::StaticSemanticOracle;

        let mut store = NodeStore::new();
        let mut changes = nativeview_store::ChangeSet::default();
        let btn = {
            let mut tx = store.tx();
            let b = tx.create();
            tx.edit::<Interaction>(b).focusable(true).tab_index(Some(0));
            tx.commit_into(&mut changes);
            b
        };
        assert!(store.is_live(btn) && !store.is_connected(btn));
        assert!(!is_focusable_node(&store, &StaticSemanticOracle, btn));

        {
            let mut tx = store.tx();
            tx.set_children(NodeId::ROOT, &[btn]);
            tx.commit_into(&mut changes);
        }
        assert!(is_focusable_node(&store, &StaticSemanticOracle, btn));

        {
            let mut tx = store.tx();
            tx.detach_child(btn);
            tx.commit_into(&mut changes);
        }
        assert!(store.is_live(btn) && !store.is_connected(btn));
        assert!(!is_focusable_node(&store, &StaticSemanticOracle, btn));
    }

    #[test]
    fn a11y_target_reachable_respects_visibility_override_aria_hidden_and_closed_overlay() {
        use crate::semantics::StaticSemanticOracle;
        use nativeview_tables::tables::{OverlayLayer, Visibility, Visual};

        let mut store = NodeStore::new();
        let mut changes = nativeview_store::ChangeSet::default();
        let (hidden_parent, visible_child, hidden_child, aria_hidden_leaf, closed_overlay_child) = {
            let mut tx = store.tx();
            let hp = tx.create();
            let vc = tx.create();
            let hc = tx.create();
            let ah = tx.create();
            let ov = tx.create();
            let ovc = tx.create();
            tx.set_children(NodeId::ROOT, &[hp, ah, ov]);
            tx.set_children(hp, &[vc, hc]);
            tx.set_children(ov, &[ovc]);
            tx.set(hp, Visual::VISIBILITY, Visibility::Hidden);
            tx.set(vc, Visual::VISIBILITY, Visibility::Visible);
            tx.edit::<Accessibility>(ah).hidden(true);
            tx.set(ov, Overlay::LAYER, OverlayLayer::Popover);
            tx.set(ov, Overlay::OPTIONS, OverlayFlags::EMPTY);
            tx.commit_into(&mut changes);
            (hp, vc, hc, ah, ovc)
        };

        assert!(!is_a11y_target_reachable(&store, &StaticSemanticOracle, hidden_parent));
        assert!(!is_a11y_target_reachable(&store, &StaticSemanticOracle, hidden_child));
        assert!(
            is_a11y_target_reachable(&store, &StaticSemanticOracle, visible_child),
            "visibility: visible child inside visibility: hidden parent must remain reachable"
        );
        assert!(!is_a11y_target_reachable(&store, &StaticSemanticOracle, aria_hidden_leaf));
        assert!(!is_a11y_target_reachable(&store, &StaticSemanticOracle, closed_overlay_child));
    }
}
