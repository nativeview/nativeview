//! Unified, zero-allocation focusability, modal tracking, and deterministic unmount focus recovery
//! over `&NodeStore`, shared across `LaidOutScene` (Skia/Headless) and `WebBackend`.

use nve_abi::NodeId;
use nve_store::{NodeStore, NveTable, TableStorage};
use nve_tables::interaction::{resolve_focus_visible, FocusModality};
use nve_tables::tables::{
    is_subtree_display_none, Accessibility, AriaRole, InputKind, Interaction, Link, Overlay,
    OverlayFlags, OverlayLayer, TextInput,
};

const MAX_TREE_DEPTH: usize = 256;
const PRE_MODAL_STACK_CAP: usize = 8;

/// Snapshot of the currently focused node's structural context used to recover focus deterministically
/// when the focused node (or any ancestor wrapper) unmounts, hides, disables, or exits a modal.
#[derive(Debug, Clone, Default)]
pub struct FocusAnchor {
    pub focused: Option<NodeId>,
    pub prev_sibling: Option<NodeId>,
    pub next_sibling: Option<NodeId>,
    /// Ancestor chain `(ancestor, child_index)` from immediate parent up to `NodeId::ROOT`.
    pub trail: Vec<(NodeId, usize)>,
    /// Bounded stack of pre-modal focused nodes for nested modal focus return (up to 8 levels;
    /// empty slots hold `NodeId::NULL`, eliminating any separate length invariant).
    pre_modal_focus: [NodeId; PRE_MODAL_STACK_CAP],
    /// Topmost open modal overlay observed on the last commit/snapshot.
    pub active_modal: Option<NodeId>,
    /// Nearest enclosing composite ARIA group (`tablist`, `menu`, `radiogroup`, `listbox`, `grid`).
    pub composite_group: Option<NodeId>,
    /// Whether `focused` had `tab_index == Some(0)` inside `composite_group`.
    pub was_roving_active: bool,
    pub was_text_entry: bool,
    pub modality: FocusModality,
}

impl FocusAnchor {
    #[inline]
    pub fn clear(&mut self) {
        self.focused = None;
        self.prev_sibling = None;
        self.next_sibling = None;
        self.trail.clear();
        self.pre_modal_focus = [NodeId::NULL; PRE_MODAL_STACK_CAP];
        self.active_modal = None;
        self.composite_group = None;
        self.was_roving_active = false;
        self.was_text_entry = false;
        self.modality = FocusModality::Pointer;
    }

    #[inline]
    pub fn push_pre_modal(&mut self, node: NodeId) {
        if node.is_null() {
            return;
        }
        if let Some(slot) = self.pre_modal_focus.iter_mut().find(|n| n.is_null()) {
            *slot = node;
        } else {
            self.pre_modal_focus.copy_within(1..PRE_MODAL_STACK_CAP, 0);
            self.pre_modal_focus[PRE_MODAL_STACK_CAP - 1] = node;
        }
    }

    #[inline]
    pub fn pop_pre_modal(&mut self) -> Option<NodeId> {
        let pos = self.pre_modal_focus.iter().rposition(|n| !n.is_null())?;
        let out = self.pre_modal_focus[pos];
        self.pre_modal_focus[pos] = NodeId::NULL;
        Some(out)
    }
}

/// Outcome of post-commit focus reconciliation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusRecoveryResult {
    /// Focused node (or lack of focus) remains valid; no focus move required.
    Unchanged,
    /// Focus moved deterministically to a surviving target node.
    Moved {
        previous: Option<NodeId>,
        next: NodeId,
        modality: FocusModality,
        focus_visible: bool,
    },
    /// Previous focused node became invalid and no focusable target exists in the active scope.
    Cleared { previous: NodeId },
}

/// Returns `true` when `id` is a live editable text-entry control (`TextInput` with non-hidden kind).
#[inline]
pub fn is_text_entry_node(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id)
        && store
            .try_row::<TextInput>(id)
            .is_some_and(|t| t.input_kind() != InputKind::Hidden)
}

/// Returns `true` when `id` or any ancestor owns a closed [`Overlay`] row.
#[inline]
pub fn is_subtree_closed_overlay(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if store
            .try_row::<Overlay>(nid)
            .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
        {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Returns `true` when `id` or any ancestor has `Interaction::disabled == true`.
#[inline]
pub fn is_subtree_disabled(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if store
            .try_row::<Interaction>(nid)
            .is_some_and(|i| i.disabled())
        {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Returns `true` when `id` is live, visible, enabled, inside no closed overlay, and focusable.
#[inline]
pub fn is_focusable_node(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_live(id)
        || is_subtree_display_none(store, id)
        || is_subtree_closed_overlay(store, id)
        || is_subtree_disabled(store, id)
    {
        return false;
    }
    if is_text_entry_node(store, id) || store.has::<Link>(id) {
        return true;
    }
    store.try_row::<Interaction>(id).is_some_and(|i| {
        let l = i.listeners();
        i.focusable()
            || i.tab_index().is_some()
            || l.contains(nve_abi::InteractionEvent::Focus)
            || l.contains(nve_abi::InteractionEvent::Blur)
    })
}

/// Returns `true` when `id` is a composite ARIA widget group using roving tabindex.
#[inline]
pub fn is_composite_aria_group(store: &NodeStore, id: NodeId) -> bool {
    store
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
            )
        })
}

/// Returns `true` when `node` equals `ancestor` or descends from `ancestor`.
#[inline]
pub fn is_within_subtree(store: &NodeStore, node: NodeId, ancestor: NodeId) -> bool {
    let mut cur = Some(node);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if nid == ancestor {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Finds the topmost open modal [`Overlay`] node in deterministic document order (zero allocs).
pub fn topmost_open_modal(store: &NodeStore, dfs_scratch: &mut Vec<NodeId>) -> Option<NodeId> {
    let TableStorage {
        owners, row_count, ..
    } = store.table_storage(Overlay::slot())?;
    let mut first_modal: Option<NodeId> = None;
    let mut open_modal_count = 0usize;
    for &nid in owners.iter().take(row_count) {
        if nid.is_null() || !store.is_live(nid) {
            continue;
        }
        let Some(ov) = store.try_row::<Overlay>(nid) else {
            continue;
        };
        if ov.layer() == OverlayLayer::Modal
            && ov.options().contains(OverlayFlags::OPEN)
            && !is_subtree_display_none(store, nid)
            && is_within_subtree(store, nid, NodeId::ROOT)
        {
            first_modal = Some(nid);
            open_modal_count += 1;
        }
    }
    if open_modal_count <= 1 {
        return first_modal;
    }
    // Multiple open modals: pick the last one in document pre-order.
    dfs_scratch.clear();
    dfs_scratch.push(NodeId::ROOT);
    let mut last_modal = first_modal;
    while let Some(cur) = dfs_scratch.pop() {
        if is_subtree_display_none(store, cur) {
            continue;
        }
        if store
            .try_row::<Overlay>(cur)
            .is_some_and(|ov| ov.layer() == OverlayLayer::Modal && ov.options().contains(OverlayFlags::OPEN))
        {
            last_modal = Some(cur);
        }
        for &child in store.children(cur).iter().rev() {
            dfs_scratch.push(child);
        }
    }
    last_modal
}

/// Finds the first focusable node inside `root`'s subtree matching `predicate` in document pre-order.
pub fn first_matching_in_subtree(
    store: &NodeStore,
    root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
    mut predicate: impl FnMut(&NodeStore, NodeId) -> bool,
) -> Option<NodeId> {
    if !store.is_live(root)
        || is_subtree_display_none(store, root)
        || is_subtree_closed_overlay(store, root)
        || is_subtree_disabled(store, root)
    {
        return None;
    }
    dfs_scratch.clear();
    dfs_scratch.push(root);
    while let Some(cur) = dfs_scratch.pop() {
        if !store.is_live(cur) {
            continue;
        }
        if cur != root
            && (nve_tables::tables::is_node_display_none(store, cur)
                || store
                    .try_row::<Overlay>(cur)
                    .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
                || store
                    .try_row::<Interaction>(cur)
                    .is_some_and(|i| i.disabled()))
        {
            continue;
        }
        if predicate(store, cur) {
            return Some(cur);
        }
        for &child in store.children(cur).iter().rev() {
            dfs_scratch.push(child);
        }
    }
    None
}

#[inline]
pub fn first_focusable_in_subtree(
    store: &NodeStore,
    root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    first_matching_in_subtree(store, root, dfs_scratch, is_focusable_node)
}

#[inline]
fn is_tabbable_node(store: &NodeStore, id: NodeId) -> bool {
    is_focusable_node(store, id)
        && store
            .try_row::<Interaction>(id)
            .and_then(|i| i.tab_index())
            .is_none_or(|ti| ti >= 0)
}

/// Captures `focused`'s sibling handles, ancestor `(parent, child_index)` trail, composite ARIA
/// group, and active modal into `anchor` (zero steady-state allocations).
pub fn snapshot_focus_anchor(
    store: &NodeStore,
    anchor: &mut FocusAnchor,
    focused: Option<NodeId>,
    modality: FocusModality,
    dfs_scratch: &mut Vec<NodeId>,
) {
    anchor.focused = focused;
    anchor.modality = modality;
    anchor.prev_sibling = None;
    anchor.next_sibling = None;
    anchor.trail.clear();
    anchor.composite_group = None;
    anchor.was_roving_active = false;
    anchor.was_text_entry = focused.is_some_and(|id| is_text_entry_node(store, id));
    anchor.active_modal = topmost_open_modal(store, dfs_scratch);

    let Some(id) = focused else {
        return;
    };
    if !store.is_live(id) {
        return;
    }

    let mut cur = id;
    for depth in 0..MAX_TREE_DEPTH {
        let Some(parent) = store.parent(cur) else {
            break;
        };
        if parent == cur {
            break;
        }
        let children = store.children(parent);
        let idx = children.iter().position(|&c| c == cur).unwrap_or(0);
        if depth == 0 {
            anchor.next_sibling = children[idx.saturating_add(1).min(children.len())..]
                .iter()
                .copied()
                .find(|&c| is_focusable_node(store, c));
            anchor.prev_sibling = children[..idx]
                .iter()
                .rev()
                .copied()
                .find(|&c| is_focusable_node(store, c));
        }
        anchor.trail.push((parent, idx));
        if anchor.composite_group.is_none() && is_composite_aria_group(store, parent) {
            anchor.composite_group = Some(parent);
        }
        cur = parent;
    }
    anchor.was_roving_active = anchor.composite_group.is_some()
        && store
            .try_row::<Interaction>(id)
            .and_then(|i| i.tab_index())
            == Some(0);
}

fn recover_from_trail(
    store: &NodeStore,
    anchor: &FocusAnchor,
    scope_root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    if let Some(next) = anchor.next_sibling
        && is_focusable_node(store, next)
        && is_within_subtree(store, next, scope_root)
    {
        return Some(next);
    }
    if let Some(prev) = anchor.prev_sibling
        && is_focusable_node(store, prev)
        && is_within_subtree(store, prev, scope_root)
    {
        return Some(prev);
    }
    for &(anc, old_idx) in &anchor.trail {
        if !store.is_live(anc)
            || is_subtree_display_none(store, anc)
            || is_subtree_closed_overlay(store, anc)
            || is_subtree_disabled(store, anc)
            || !is_within_subtree(store, anc, scope_root)
        {
            continue;
        }
        let children = store.children(anc);
        let split = old_idx.min(children.len());
        for &child in &children[split..] {
            if let Some(found) = first_focusable_in_subtree(store, child, dfs_scratch) {
                return Some(found);
            }
        }
        for &child in children[..split].iter().rev() {
            if let Some(found) = first_focusable_in_subtree(store, child, dfs_scratch) {
                return Some(found);
            }
        }
        if is_focusable_node(store, anc) {
            return Some(anc);
        }
    }
    first_matching_in_subtree(store, scope_root, dfs_scratch, is_tabbable_node)
        .or_else(|| first_focusable_in_subtree(store, scope_root, dfs_scratch))
}

fn pick_modal_initial_focus(
    store: &NodeStore,
    modal_root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    first_matching_in_subtree(store, modal_root, dfs_scratch, |s, id| {
        is_focusable_node(s, id)
            && s.try_row::<Interaction>(id).is_some_and(|i| i.autofocus())
    })
    .or_else(|| first_matching_in_subtree(store, modal_root, dfs_scratch, is_tabbable_node))
    .or_else(|| first_focusable_in_subtree(store, modal_root, dfs_scratch))
}

/// Resolves deterministic focus recovery after a committed `NodeStore` mutation (zero allocs).
///
/// Handles:
/// - modal open (`pre_modal_focus` push + `autofocus`/first focusable entry),
/// - modal close (`explicit_return_focus` -> `pre_modal_focus.pop()` -> trail fallback),
/// - roving `tab_index: 0 -> -1` demotion inside composite ARIA groups, and
/// - focused node/ancestor unmount, `display: none`, closed overlay, or disablement.
pub fn resolve_focus_recovery(
    store: &NodeStore,
    anchor: &mut FocusAnchor,
    last_input: FocusModality,
    current_focused: Option<NodeId>,
    explicit_return_focus: Option<NodeId>,
    dfs_scratch: &mut Vec<NodeId>,
) -> FocusRecoveryResult {
    let prev_modal = anchor.active_modal;
    let new_modal = topmost_open_modal(store, dfs_scratch);
    let prev_focus = current_focused.or(anchor.focused);

    // 1. A new modal opened (or took top-most focus scope).
    if let Some(modal_id) = new_modal
        && new_modal != prev_modal
    {
        if let Some(prev_f) = prev_focus
            && store.is_live(prev_f)
            && !is_within_subtree(store, prev_f, modal_id)
        {
            anchor.push_pre_modal(prev_f);
        }
        anchor.active_modal = Some(modal_id);
        if let Some(cur) = current_focused
            && is_focusable_node(store, cur)
            && is_within_subtree(store, cur, modal_id)
        {
            snapshot_focus_anchor(store, anchor, Some(cur), anchor.modality, dfs_scratch);
            return FocusRecoveryResult::Unchanged;
        }
        if let Some(next) = pick_modal_initial_focus(store, modal_id, dfs_scratch) {
            let fv = resolve_focus_visible(
                FocusModality::Programmatic,
                last_input,
                is_text_entry_node(store, next),
            );
            snapshot_focus_anchor(
                store,
                anchor,
                Some(next),
                FocusModality::Programmatic,
                dfs_scratch,
            );
            return FocusRecoveryResult::Moved {
                previous: prev_focus,
                next,
                modality: FocusModality::Programmatic,
                focus_visible: fv,
            };
        }
        anchor.focused = None;
        return match prev_focus {
            Some(previous) => FocusRecoveryResult::Cleared { previous },
            None => FocusRecoveryResult::Unchanged,
        };
    }

    // 2. Topmost modal closed (or changed downward to an underlying modal / document root).
    if let Some(closed_modal) = prev_modal
        && new_modal != prev_modal
    {
        anchor.active_modal = new_modal;
        let scope_root = new_modal.unwrap_or(NodeId::ROOT);
        let needs_return = prev_focus.is_none_or(|p| {
            !is_focusable_node(store, p)
                || !is_within_subtree(store, p, scope_root)
                || is_within_subtree(store, p, closed_modal)
        });
        if needs_return {
            let mut returned = explicit_return_focus
                .filter(|&id| is_focusable_node(store, id) && is_within_subtree(store, id, scope_root));
            while returned.is_none() {
                let Some(candidate) = anchor.pop_pre_modal() else {
                    break;
                };
                if is_focusable_node(store, candidate)
                    && is_within_subtree(store, candidate, scope_root)
                {
                    returned = Some(candidate);
                }
            }
            let target =
                returned.or_else(|| recover_from_trail(store, anchor, scope_root, dfs_scratch));
            if let Some(next) = target {
                let fv = resolve_focus_visible(
                    FocusModality::Programmatic,
                    last_input,
                    is_text_entry_node(store, next),
                );
                snapshot_focus_anchor(
                    store,
                    anchor,
                    Some(next),
                    FocusModality::Programmatic,
                    dfs_scratch,
                );
                return FocusRecoveryResult::Moved {
                    previous: prev_focus,
                    next,
                    modality: FocusModality::Programmatic,
                    focus_visible: fv,
                };
            }
            anchor.focused = None;
            return match prev_focus {
                Some(previous) => FocusRecoveryResult::Cleared { previous },
                None => FocusRecoveryResult::Unchanged,
            };
        }
    }

    anchor.active_modal = new_modal;
    let scope_root = new_modal.unwrap_or(NodeId::ROOT);

    let Some(prev_id) = prev_focus else {
        return FocusRecoveryResult::Unchanged;
    };

    // 3. Focused node still live & focusable inside active scope: check roving tabindex demotion.
    if is_focusable_node(store, prev_id) && is_within_subtree(store, prev_id, scope_root) {
        if anchor.was_roving_active
            && let Some(group) = anchor.composite_group
            && store.is_live(group)
            && is_within_subtree(store, group, scope_root)
            && store
                .try_row::<Interaction>(prev_id)
                .and_then(|i| i.tab_index())
                == Some(-1)
            && let Some(next) = first_matching_in_subtree(store, group, dfs_scratch, |s, id| {
                id != prev_id
                    && is_focusable_node(s, id)
                    && s.try_row::<Interaction>(id).and_then(|i| i.tab_index()) == Some(0)
            })
        {
            let fv = resolve_focus_visible(
                FocusModality::Programmatic,
                last_input,
                is_text_entry_node(store, next),
            );
            snapshot_focus_anchor(
                store,
                anchor,
                Some(next),
                FocusModality::Programmatic,
                dfs_scratch,
            );
            return FocusRecoveryResult::Moved {
                previous: Some(prev_id),
                next,
                modality: FocusModality::Programmatic,
                focus_visible: fv,
            };
        }
        snapshot_focus_anchor(store, anchor, Some(prev_id), anchor.modality, dfs_scratch);
        return FocusRecoveryResult::Unchanged;
    }

    // 4. Focused node became invalid (unmounted / display:none / closed overlay / disabled / out of scope).
    if let Some(next) = recover_from_trail(store, anchor, scope_root, dfs_scratch) {
        let fv = resolve_focus_visible(
            FocusModality::Programmatic,
            last_input,
            is_text_entry_node(store, next),
        );
        snapshot_focus_anchor(
            store,
            anchor,
            Some(next),
            FocusModality::Programmatic,
            dfs_scratch,
        );
        FocusRecoveryResult::Moved {
            previous: Some(prev_id),
            next,
            modality: FocusModality::Programmatic,
            focus_visible: fv,
        }
    } else {
        anchor.focused = None;
        anchor.prev_sibling = None;
        anchor.next_sibling = None;
        anchor.trail.clear();
        FocusRecoveryResult::Cleared { previous: prev_id }
    }
}
