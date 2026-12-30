//! Unified, zero-allocation focusability, modal tracking, and deterministic unmount focus recovery
//! over `&NodeStore`, shared across `LaidOutScene` (Skia/Headless) and `WebBackend`.

use nativeview_abi::NodeId;
use nativeview_store::{NodeStore, NvTable, TableStorage};
use nativeview_tables::interaction::{resolve_focus_visible, FocusModality};
use crate::semantics::SemanticStyleOracle;
use nativeview_tables::tables::{DebugId, Interaction, Overlay};

pub use crate::focus_query::{
    first_focusable_in_subtree, first_matching_in_subtree, is_composite_aria_group,
    is_focusable_node, is_focusable_self, is_subtree_closed_overlay, is_subtree_disabled,
    is_tabbable_self, is_text_entry_node, is_within_subtree, topmost_open_modal,
};
use crate::focus_query::{is_open_modal, pick_modal_initial_focus, MAX_TREE_DEPTH};

const PRE_MODAL_STACK_CAP: usize = 8;

/// Paired `(modal, saved_return_focus, explicit_return_focus)` entry in [`FocusAnchor`]'s inline
/// modal stack. Empty slots use `modal == NodeId::NULL` so no separate length field is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ModalStackEntry {
    modal: NodeId,
    return_focus: NodeId,
    explicit_return_focus: NodeId,
}

impl Default for ModalStackEntry {
    #[inline]
    fn default() -> Self {
        Self {
            modal: NodeId::NULL,
            return_focus: NodeId::NULL,
            explicit_return_focus: NodeId::NULL,
        }
    }
}

/// Resolves `Overlay::return_focus_id` on `modal` to a live connected node matching `DebugId::id`
/// (preferred) or `DebugId::test_id`, skipping `modal` itself and its descendants. Zero heap
/// allocations.
fn resolve_overlay_return_focus(store: &NodeStore, modal: NodeId) -> Option<NodeId> {
    let target_id = store.try_row::<Overlay>(modal)?.return_focus_id();
    if target_id.is_empty() {
        return None;
    }
    let TableStorage {
        owners, row_count, ..
    } = store.table_storage(DebugId::slot())?;
    let mut test_id_fallback = None;
    for &nid in owners.iter().take(row_count) {
        if nid.is_null() || nid == modal {
            continue;
        }
        let Some(d) = store.try_row::<DebugId>(nid) else {
            continue;
        };
        let exact_id = d.id() == target_id;
        let fallback_tid = !exact_id && test_id_fallback.is_none() && d.test_id() == target_id;
        if !exact_id && !fallback_tid {
            continue;
        }
        if !store.is_connected(nid) || is_within_subtree(store, nid, modal) {
            continue;
        }
        if exact_id {
            return Some(nid);
        }
        test_id_fallback = Some(nid);
    }
    test_id_fallback
}

/// Resolves the authoritative explicit return-focus target for a closed modal stack entry:
/// if the modal stayed mounted (`keep_mounted`), its live `Overlay::return_focus_id` wins (so
/// clearing it on the close commit takes effect immediately); if unmounted, the target captured
/// while it was open is used.
#[inline]
fn entry_explicit_return_focus(store: &NodeStore, entry: ModalStackEntry) -> Option<NodeId> {
    if store.is_live(entry.modal) && store.has::<Overlay>(entry.modal) {
        resolve_overlay_return_focus(store, entry.modal)
    } else if !entry.explicit_return_focus.is_null() {
        Some(entry.explicit_return_focus)
    } else {
        None
    }
}
/// Snapshot of the currently focused node's structural context used to recover focus deterministically
/// when the focused node (or any ancestor wrapper) unmounts, hides, disables, or exits a modal.
#[derive(Debug, Clone, Default)]
pub struct FocusAnchor {
    /// Node that held focus when the snapshot was taken.
    pub focused: Option<NodeId>,
    /// Immediate previous sibling of `focused`, if any.
    pub prev_sibling: Option<NodeId>,
    /// Immediate next sibling of `focused`, if any.
    pub next_sibling: Option<NodeId>,
    /// Ancestor chain `(ancestor, child_index)` from immediate parent up to `NodeId::ROOT`.
    pub trail: Vec<(NodeId, usize)>,
    /// Bounded stack of open modals paired with their pre-modal return focus (up to 8 levels).
    modal_stack: [ModalStackEntry; PRE_MODAL_STACK_CAP],
    /// Topmost open modal overlay observed on the last commit/snapshot.
    pub active_modal: Option<NodeId>,
    /// Nearest enclosing composite ARIA group (`tablist`, `menu`, `radiogroup`, `listbox`, `grid`).
    pub composite_group: Option<NodeId>,
    /// Whether `focused` had `tab_index == Some(0)` inside `composite_group`.
    pub was_roving_active: bool,
    /// Whether `focused` was a text-entry control (affects `:focus-visible` recovery).
    pub was_text_entry: bool,
    /// Focus modality active when the anchor was recorded.
    pub modality: FocusModality,
}

impl FocusAnchor {
    /// Copies `src` into `self` while reusing `self.trail`'s heap capacity (zero steady-state
    /// allocations when syncing focus state across scratch scenes).
    #[inline]
    pub fn copy_from(&mut self, src: &Self) {
        self.focused = src.focused;
        self.prev_sibling = src.prev_sibling;
        self.next_sibling = src.next_sibling;
        self.trail.clear();
        self.trail.extend_from_slice(&src.trail);
        self.modal_stack = src.modal_stack;
        self.active_modal = src.active_modal;
        self.composite_group = src.composite_group;
        self.was_roving_active = src.was_roving_active;
        self.was_text_entry = src.was_text_entry;
        self.modality = src.modality;
    }

    /// Resets the anchor and modal stack to an empty unfocused state.
    #[inline]
    pub fn clear(&mut self) {
        self.focused = None;
        self.prev_sibling = None;
        self.next_sibling = None;
        self.trail.clear();
        self.modal_stack = [ModalStackEntry::default(); PRE_MODAL_STACK_CAP];
        self.active_modal = None;
        self.composite_group = None;
        self.was_roving_active = false;
        self.was_text_entry = false;
        self.modality = FocusModality::Pointer;
    }

    #[inline]
    fn modal_stack_index(&self, modal: NodeId) -> Option<usize> {
        if modal.is_null() {
            return None;
        }
        self.modal_stack.iter().position(|e| e.modal == modal)
    }

    #[inline]
    fn push_modal(
        &mut self,
        modal: NodeId,
        return_focus: Option<NodeId>,
        explicit_return_focus: Option<NodeId>,
    ) {
        if modal.is_null() {
            return;
        }
        if let Some(idx) = self.modal_stack_index(modal) {
            self.modal_stack[idx].explicit_return_focus =
                explicit_return_focus.unwrap_or(NodeId::NULL);
            return;
        }
        let entry = ModalStackEntry {
            modal,
            return_focus: return_focus.unwrap_or(NodeId::NULL),
            explicit_return_focus: explicit_return_focus.unwrap_or(NodeId::NULL),
        };
        if let Some(slot) = self.modal_stack.iter_mut().find(|e| e.modal.is_null()) {
            *slot = entry;
        } else {
            self.modal_stack.copy_within(1..PRE_MODAL_STACK_CAP, 0);
            self.modal_stack[PRE_MODAL_STACK_CAP - 1] = entry;
        }
    }

    #[inline]
    fn unwind_modals_above<O: SemanticStyleOracle + ?Sized>(
        &mut self,
        target_modal: Option<NodeId>,
        store: &NodeStore,
        oracle: &O,
        scope_root: NodeId,
    ) -> (Option<NodeId>, Option<NodeId>, bool) {
        let stop_len = target_modal
            .and_then(|m| self.modal_stack_index(m))
            .map_or(0, |idx| idx + 1);
        let mut explicit = None;
        let mut returned = None;
        let mut had_focus = false;
        for idx in (stop_len..PRE_MODAL_STACK_CAP).rev() {
            let entry = self.modal_stack[idx];
            if entry.modal.is_null() {
                continue;
            }
            self.modal_stack[idx] = ModalStackEntry::default();
            had_focus |= !entry.return_focus.is_null() || !entry.explicit_return_focus.is_null();
            if explicit.is_none()
                && let Some(cand) = entry_explicit_return_focus(store, entry)
                && is_focusable_node(store, oracle, cand)
                && is_within_subtree(store, cand, scope_root)
            {
                explicit = Some(cand);
            }
            if returned.is_none()
                && !entry.return_focus.is_null()
                && is_focusable_node(store, oracle, entry.return_focus)
                && is_within_subtree(store, entry.return_focus, scope_root)
            {
                returned = Some(entry.return_focus);
            }
        }
        (explicit, returned, had_focus)
    }

    #[inline]
    fn prune_closed_top_modals<O: SemanticStyleOracle + ?Sized>(
        &mut self,
        store: &NodeStore,
        oracle: &O,
        exclude_subtree: NodeId,
    ) -> Option<NodeId> {
        let mut carried = None;
        for idx in (0..PRE_MODAL_STACK_CAP).rev() {
            let entry = self.modal_stack[idx];
            if entry.modal.is_null() {
                continue;
            }
            if is_open_modal(store, oracle, entry.modal) {
                break;
            }
            self.modal_stack[idx] = ModalStackEntry::default();
            if carried.is_none() {
                let explicit = entry_explicit_return_focus(store, entry).unwrap_or(NodeId::NULL);
                for cand in [explicit, entry.return_focus] {
                    if !cand.is_null()
                        && is_focusable_node(store, oracle, cand)
                        && !is_within_subtree(store, cand, exclude_subtree)
                    {
                        carried = Some(cand);
                        break;
                    }
                }
            }
        }
        carried
    }
}

/// Outcome of post-commit focus reconciliation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusRecoveryResult {
    /// Focused node (or lack of focus) remains valid; no focus move required.
    Unchanged,
    /// Focus moved deterministically to a surviving target node.
    Moved {
        /// Node that previously held focus, if any.
        previous: Option<NodeId>,
        /// Surviving node selected to receive focus.
        next: NodeId,
        /// Modality associated with the recovered focus transition.
        modality: FocusModality,
        /// Whether `:focus-visible` should be active on `next`.
        focus_visible: bool,
    },
    /// Previous focused node became invalid and no focusable target exists in the active scope.
    Cleared {
        /// Previously focused node that was cleared.
        previous: NodeId,
    },
}


/// Captures `focused`'s sibling handles, ancestor `(parent, child_index)` trail, composite ARIA
/// group, and active modal into `anchor` (zero steady-state allocations).
pub fn snapshot_focus_anchor<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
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
    let topmost = topmost_open_modal(store, oracle, dfs_scratch);
    anchor.active_modal = topmost;
    if let Some(m) = topmost {
        anchor.push_modal(m, None, resolve_overlay_return_focus(store, m));
    }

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
                .find(|&c| is_focusable_node(store, oracle, c));
            anchor.prev_sibling = children[..idx]
                .iter()
                .rev()
                .copied()
                .find(|&c| is_focusable_node(store, oracle, c));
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

/// Node reached from `anc` (`trail.last()`'s parent) by descending the recorded child indices
/// of `trail` (innermost first), or `None` when the current tree is shallower or narrower.
fn node_at_trail_path(store: &NodeStore, anc: NodeId, trail: &[(NodeId, usize)]) -> Option<NodeId> {
    trail
        .iter()
        .rev()
        .try_fold(anc, |cur, &(_, idx)| store.children(cur).get(idx).copied())
}

fn recover_from_trail<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    anchor: &FocusAnchor,
    scope_root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    if let Some(next) = anchor.next_sibling
        && is_focusable_node(store, oracle, next)
        && is_within_subtree(store, next, scope_root)
    {
        return Some(next);
    }
    if let Some(prev) = anchor.prev_sibling
        && is_focusable_node(store, oracle, prev)
        && is_within_subtree(store, prev, scope_root)
    {
        return Some(prev);
    }
    for (depth, &(anc, old_idx)) in anchor.trail.iter().enumerate() {
        if !store.is_live(anc)
            || oracle.is_subtree_display_none(store, anc)
            || is_subtree_closed_overlay(store, anc)
            || is_subtree_disabled(store, anc)
            || !is_within_subtree(store, anc, scope_root)
        {
            continue;
        }
        // A re-rendered subtree (a keyless `Match` rebuild) puts the focused node's replacement
        // at the same child-index path below the surviving ancestor: keep focus on it.
        if let Some(same) = node_at_trail_path(store, anc, &anchor.trail[..=depth])
            && is_focusable_node(store, oracle, same)
        {
            return Some(same);
        }
        let children = store.children(anc);
        let split = old_idx.min(children.len());
        for &child in &children[split..] {
            if let Some(found) = first_focusable_in_subtree(store, oracle, child, dfs_scratch) {
                return Some(found);
            }
        }
        for &child in children[..split].iter().rev() {
            if let Some(found) = first_focusable_in_subtree(store, oracle, child, dfs_scratch) {
                return Some(found);
            }
        }
        // `anc`'s own subtree checks ran above; still guard visibility and inertness.
        if is_focusable_self(store, anc)
            && !crate::semantics::resolve_effective_visibility_hidden(store, oracle, anc)
            && !oracle.is_inert(store, anc)
        {
            return Some(anc);
        }
    }
    first_matching_in_subtree(store, oracle, scope_root, dfs_scratch, is_tabbable_self)
        .or_else(|| first_focusable_in_subtree(store, oracle, scope_root, dfs_scratch))
}

/// Resolves deterministic focus recovery after a committed `NodeStore` mutation (zero allocs).
///
/// Handles:
/// - modal open (`pre_modal_focus` push + `autofocus`/first focusable entry),
/// - modal close (`explicit_return_focus` -> `pre_modal_focus.pop()` -> trail fallback),
/// - roving `tab_index: 0 -> -1` demotion inside composite ARIA groups, and
/// - focused node/ancestor unmount, `display: none`, closed overlay, or disablement (after a tap or a click, never into a text
///   field, unless one had the focus).
///
/// `oracle` resolves effective `display` for the top-layer / modal predicate
/// (`[INV:top-layer-single-definition]`): `LaidOutScene` passes its `DisplayEnv`, store-only
/// callers `StaticSemanticOracle`.
pub fn resolve_focus_recovery<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    anchor: &mut FocusAnchor,
    last_input: FocusModality,
    current_focused: Option<NodeId>,
    explicit_return_focus: Option<NodeId>,
    dfs_scratch: &mut Vec<NodeId>,
) -> FocusRecoveryResult {
    let prev_modal = anchor.active_modal;
    let new_modal = topmost_open_modal(store, oracle, dfs_scratch);
    let prev_focus = current_focused.or(anchor.focused);
    let prev_modal_closed =
        prev_modal.is_some_and(|pm| {
            new_modal != Some(pm) && !is_open_modal(store, oracle, pm)
        });
    let closing_to_underlying = prev_modal_closed
        && (new_modal.is_none()
            || new_modal.is_some_and(|nm| anchor.modal_stack_index(nm).is_some()));

    // 1. Topmost modal closed (to document root or downward to an already-open underlying modal).
    if let Some(closed_modal) = prev_modal
        && closing_to_underlying
    {
        anchor.active_modal = new_modal;
        let scope_root = new_modal.unwrap_or(NodeId::ROOT);
        let (popped_explicit, popped_return, had_focus) =
            anchor.unwind_modals_above(new_modal, store, oracle, scope_root);
        let overlay_explicit = popped_explicit.or_else(|| {
            (store.is_live(closed_modal) && store.has::<Overlay>(closed_modal))
                .then(|| resolve_overlay_return_focus(store, closed_modal))
                .flatten()
                .filter(|&id| {
                    is_focusable_node(store, oracle, id) && is_within_subtree(store, id, scope_root)
                })
        });
        let needs_return = prev_focus.is_none_or(|p| {
            !is_focusable_node(store, oracle, p)
                || !is_within_subtree(store, p, scope_root)
                || is_within_subtree(store, p, closed_modal)
        });
        if needs_return {
            let target = explicit_return_focus
                .filter(|&id| is_focusable_node(store, oracle, id) && is_within_subtree(store, id, scope_root))
                .or(overlay_explicit)
                .or(popped_return)
                // Nothing had the focus when the modal opened (a tap on a touch screen): nothing gets it back.
                .or_else(|| {
                    (had_focus || new_modal.is_some())
                        .then(|| recover_from_trail(store, oracle, anchor, scope_root, dfs_scratch))
                        .flatten()
                });
            if let Some(next) = target {
                let fv = resolve_focus_visible(
                    FocusModality::Programmatic,
                    last_input,
                    is_text_entry_node(store, next),
                );
                snapshot_focus_anchor(store, oracle,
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
    } else if let Some(modal_id) = new_modal
        && new_modal != prev_modal
    {
        // 2. A brand-new modal opened (either atop the current scope or via atomic swap `B -> C`).
        let carried_return = anchor.prune_closed_top_modals(store, oracle, modal_id);
        let saved_return = if prev_modal_closed {
            // Atomic swap (`prev_modal` closed while `modal_id` opened): carry forward the closed
            // modal's return focus instead of pushing a dead/closed-modal button onto the stack.
            carried_return.or_else(|| {
                prev_focus.filter(|&id| {
                    is_focusable_node(store, oracle, id)
                        && !is_within_subtree(store, id, modal_id)
                        && prev_modal.is_none_or(|pm| !is_within_subtree(store, id, pm))
                })
            })
        } else {
            // Normal open: prefer live `current_focused` outside `modal_id`, falling back to
            // `anchor.focused` when imperative `autofocus`/`showModal()` already moved DOM focus
            // inside `modal_id` before `resolve_focus_recovery` ran.
            current_focused
                .filter(|&id| store.is_live(id) && !is_within_subtree(store, id, modal_id))
                .or_else(|| {
                    anchor
                        .focused
                        .filter(|&id| store.is_live(id) && !is_within_subtree(store, id, modal_id))
                })
        };
        anchor.push_modal(
            modal_id,
            saved_return,
            resolve_overlay_return_focus(store, modal_id),
        );
        anchor.active_modal = Some(modal_id);
        if let Some(cur) = current_focused
            && is_focusable_node(store, oracle, cur)
            && is_within_subtree(store, cur, modal_id)
        {
            snapshot_focus_anchor(store, oracle, anchor, Some(cur), anchor.modality, dfs_scratch);
            return FocusRecoveryResult::Unchanged;
        }
        if let Some(next) = pick_modal_initial_focus(store, oracle, modal_id, dfs_scratch) {
            let fv = resolve_focus_visible(
                FocusModality::Programmatic,
                last_input,
                is_text_entry_node(store, next),
            );
            snapshot_focus_anchor(store, oracle,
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

    anchor.active_modal = new_modal;
    if let Some(m) = new_modal {
        anchor.push_modal(m, None, resolve_overlay_return_focus(store, m));
    }
    let scope_root = new_modal.unwrap_or(NodeId::ROOT);

    let Some(prev_id) = prev_focus else {
        return FocusRecoveryResult::Unchanged;
    };

    // 3. Focused node still live & focusable inside active scope: check roving tabindex demotion.
    if is_focusable_node(store, oracle, prev_id) && is_within_subtree(store, prev_id, scope_root) {
        if anchor.was_roving_active
            && let Some(group) = anchor.composite_group
            && store.is_live(group)
            && is_within_subtree(store, group, scope_root)
            && store
                .try_row::<Interaction>(prev_id)
                .and_then(|i| i.tab_index())
                == Some(-1)
            && let Some(next) = first_matching_in_subtree(store, oracle, group, dfs_scratch, |s, id| {
                id != prev_id
                    && is_focusable_self(s, id)
                    && s.try_row::<Interaction>(id).and_then(|i| i.tab_index()) == Some(0)
            })
        {
            let fv = resolve_focus_visible(
                FocusModality::Programmatic,
                last_input,
                is_text_entry_node(store, next),
            );
            snapshot_focus_anchor(store, oracle,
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
        snapshot_focus_anchor(store, oracle, anchor, Some(prev_id), anchor.modality, dfs_scratch);
        return FocusRecoveryResult::Unchanged;
    }

    // 4. Focused node became invalid (unmounted / display:none / closed overlay / disabled / out of scope).
    // After a tap or a click it does not go into a text field that nobody chose: on a phone, that would open the keyboard. If
    // the lost element was a field itself, somebody is writing, and the next field may have it.
    let nobody_writes = last_input == FocusModality::Pointer && !anchor.was_text_entry;
    if let Some(next) = recover_from_trail(store, oracle, anchor, scope_root, dfs_scratch)
        .filter(|&next| !(nobody_writes && is_text_entry_node(store, next)))
    {
        let fv = resolve_focus_visible(
            FocusModality::Programmatic,
            last_input,
            is_text_entry_node(store, next),
        );
        snapshot_focus_anchor(store, oracle,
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
