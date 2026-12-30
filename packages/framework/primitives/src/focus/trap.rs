//! Live `NodeStore`-backed [`FocusTrap`] reusing `nativeview_engine::collect_subtree_tab_order`
//! (the exact HTML sequential tab-order rules of `TabOrderPolicy`) and `ModalAwareSemanticOracle`,
//! dynamically tracking mounted, unmounted, disabled, `inert`, and nested-modal descendants with
//! zero manual `focusable_ids` lists and zero legacy static shims.

use std::rc::Rc;

use nativeview_engine::semantics::{
    ClosingModalSemanticOracle, ModalAwareSemanticOracle, StaticSemanticOracle,
    topmost_open_modal_excluding,
};
use nativeview_engine::{
    collect_subtree_tab_order, find_node_by_focus_label, is_focusable_node, node_authored_dom_id,
    node_focus_label, pick_modal_initial_focus,
};
use nativeview_reactive::{CopyProp, create_effect_with_payload_in_scope, current_scope_id};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::Interaction;
use nativeview_view::{ChildTarget, MountCx, NodeRef, View, with_mount_cx};

/// Outcome produced by [`FocusTrap::handle_key_in_store`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusTrapAction {
    /// Focus moved within the trap to this element label (`DebugId::id`, `test_id`, or `nv-node-<raw>`).
    FocusChanged(String),
    /// Key was not handled by the trap.
    Ignored,
}

#[inline]
fn label_for_node(store: &NodeStore, id: NodeId) -> String {
    node_focus_label(store, id)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("nv-node-{}", id.raw()))
}

/// Validates whether a previously focused return target may legally receive focus in `store`
/// (live, connected, focusable, and not inert under any remaining open modal excluding
/// `closing_root`).
pub fn validate_return_focus(
    store: &NodeStore,
    closing_root: Option<NodeId>,
    previous_node: Option<NodeId>,
    previous_label: Option<&str>,
) -> Option<String> {
    let mut scratch = Vec::new();
    let active_modal =
        topmost_open_modal_excluding(store, &StaticSemanticOracle, closing_root, &mut scratch);
    let oracle = ClosingModalSemanticOracle {
        closing: closing_root,
    };
    if let Some(prev_node) = previous_node {
        if !store.is_live(prev_node)
            || !store.is_connected(prev_node)
            || !is_focusable_node(store, &oracle, prev_node)
        {
            return None;
        }
        return Some(
            previous_label
                .map(str::to_owned)
                .unwrap_or_else(|| label_for_node(store, prev_node)),
        );
    }
    let label = previous_label.filter(|s| !s.is_empty())?;
    if let Some(resolved) = find_node_by_focus_label(store, label) {
        if !is_focusable_node(store, &oracle, resolved) {
            return None;
        }
        return Some(label.to_owned());
    }
    // External (non-store) trigger ID: only restore when no remaining open modal keeps the page inert.
    active_modal.is_none().then(|| label.to_owned())
}

/// Live `NodeStore` focus trap for modal overlays (`Dialog`, `Sheet`, `Popover`, `DropdownMenu`).
///
/// Traps `Tab` / `Shift+Tab` inside live [`NodeStore`] focusable descendants (reusing
/// `TabOrderPolicy` sequential order and `ModalAwareSemanticOracle`) and restores validated
/// `previous_focus` on deactivation. `Escape` is a runtime close request, never handled here
/// ([INV:close-request-single-path]).
#[derive(Debug, Clone, Default)]
pub struct FocusTrap {
    open: bool,
    root: Option<NodeId>,
    active_node: Option<NodeId>,
    active_label: Option<String>,
    /// Authored DOM `id` (`DebugId::id`) ONLY — never `test_id` or synthetic `nv-node-*`, safe
    /// for ARIA IDREF attributes such as `aria-controls`.
    active_dom_id: Option<String>,
    previous_focus: Option<String>,
    previous_focus_node: Option<NodeId>,
    pos_buf: Vec<(i16, NodeId)>,
    pos_sort_buf: Vec<(i16, NodeId)>,
    nat_buf: Vec<NodeId>,
}

impl PartialEq for FocusTrap {
    fn eq(&self, other: &Self) -> bool {
        self.open == other.open
            && self.root == other.root
            && self.active_node == other.active_node
            && self.active_label == other.active_label
            && self.active_dom_id == other.active_dom_id
            && self.previous_focus == other.previous_focus
            && self.previous_focus_node == other.previous_focus_node
    }
}

impl Eq for FocusTrap {}

impl FocusTrap {
    /// Returns `true` while the trap is active.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Returns the currently focused item label inside the trap, if any.
    #[inline]
    pub fn active(&self) -> Option<&str> {
        self.active_label.as_deref()
    }

    /// Returns the authored DOM `id` (`DebugId::id`) of the focused node inside the trap, or
    /// `None` when anonymous/test-id-only (safe to publish into `aria-controls`).
    #[inline]
    pub fn active_dom_id(&self) -> Option<&str> {
        self.active_dom_id.as_deref()
    }

    /// Returns the currently focused [`NodeId`] inside the trap.
    #[inline]
    pub fn active_node(&self) -> Option<NodeId> {
        self.active_node
    }

    /// Returns the element label remembered for focus restoration on deactivation.
    #[inline]
    pub fn previous_focus(&self) -> Option<&str> {
        self.previous_focus.as_deref()
    }

    /// Returns the resolved [`NodeId`] remembered for validated focus restoration, if present in store.
    #[inline]
    pub fn previous_focus_node(&self) -> Option<NodeId> {
        self.previous_focus_node
    }

    /// Updates the remembered return-focus label while the trap is open (e.g. when a reactive
    /// `previous_focus` switches to a docked pill on minimize), clearing the cached node handle so
    /// [`Self::deactivate_in_store`] resolves the updated target against the live store.
    pub fn set_previous_focus(&mut self, previous_focus: Option<String>) {
        if self.previous_focus != previous_focus {
            self.previous_focus_node = None;
            self.previous_focus = previous_focus;
        }
    }

    /// Activates the trap against the live [`NodeStore`] rooted at `root`: selects the first
    /// `autofocus` descendant, else `root` if it has `autofocus`, else lowest positive `tab_index`, else first tabbable descendant
    /// under [`ModalAwareSemanticOracle`], remembering `previous_focus` (and its live `NodeId`).
    pub fn activate_in_store(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        previous_focus: Option<String>,
    ) -> Option<String> {
        self.open = true;
        self.root = Some(root);
        self.previous_focus_node = previous_focus
            .as_deref()
            .and_then(|lbl| find_node_by_focus_label(store, lbl));
        self.previous_focus = previous_focus;
        let oracle = ModalAwareSemanticOracle;
        collect_subtree_tab_order(
            store,
            &oracle,
            root,
            &mut self.pos_buf,
            &mut self.pos_sort_buf,
            &mut self.nat_buf,
        );
        let mut dfs_scratch = Vec::new();
        let initial = pick_modal_initial_focus(store, &oracle, root, &mut dfs_scratch)
            .filter(|&id| id != root || store.try_row::<Interaction>(id).is_some_and(|i| i.autofocus()))
            .or_else(|| self.pos_buf.first().map(|&(_, id)| id))
            .or_else(|| self.nat_buf.first().copied());
        self.active_node = initial;
        self.active_dom_id =
            initial.and_then(|id| node_authored_dom_id(store, id).map(str::to_owned));
        let label = initial.map(|id| label_for_node(store, id));
        self.active_label = label.clone();
        label
    }

    /// Deactivates the trap and validates the return-focus target against the live [`NodeStore`]
    /// (never resurrecting disabled/detached nodes or hijacking focus from a higher open modal).
    pub fn deactivate_in_store(&mut self, store: &NodeStore) -> Option<String> {
        let closing_root = self.root.take();
        self.open = false;
        self.active_node = None;
        self.active_label = None;
        self.active_dom_id = None;
        let prev_label = self.previous_focus.take();
        let prev_node = self.previous_focus_node.take();
        validate_return_focus(store, closing_root, prev_node, prev_label.as_deref())
    }

    /// Deactivates the trap without store validation (for store-less cleanup fallbacks).
    pub fn deactivate(&mut self) -> Option<String> {
        self.open = false;
        self.root = None;
        self.active_node = None;
        self.active_label = None;
        self.active_dom_id = None;
        self.previous_focus_node = None;
        self.previous_focus.take()
    }

    /// Processes `Tab` / `Shift+Tab` LIVE against `store` rooted at `root` using
    /// `TabOrderPolicy` sequential order and [`ModalAwareSemanticOracle`], anchored at the real
    /// `current_focused` node (falling back to cached `active_node` when focus sits on `root` or
    /// outside the tab list).
    pub fn handle_key_in_store(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        current_focused: Option<NodeId>,
        key: &str,
        shift: bool,
    ) -> FocusTrapAction {
        if !self.open || key != "Tab" {
            return FocusTrapAction::Ignored;
        }
        let oracle = ModalAwareSemanticOracle;
        collect_subtree_tab_order(
            store,
            &oracle,
            root,
            &mut self.pos_buf,
            &mut self.pos_sort_buf,
            &mut self.nat_buf,
        );
        let pos_len = self.pos_buf.len();
        let nat_len = self.nat_buf.len();
        let total = pos_len + nat_len;
        if total == 0 {
            self.active_node = None;
            self.active_label = None;
            self.active_dom_id = None;
            return FocusTrapAction::Ignored;
        }
        let at = |idx: usize| -> NodeId {
            if idx < pos_len {
                self.pos_buf[idx].1
            } else {
                self.nat_buf[idx - pos_len]
            }
        };
        let cur_idx = current_focused
            .filter(|&n| !n.is_null() && n != root)
            .and_then(|cur| (0..total).find(|&i| at(i) == cur))
            .or_else(|| {
                self.active_node
                    .and_then(|cur| (0..total).find(|&i| at(i) == cur))
            })
            .or_else(|| {
                let active_id = self.active_label.as_deref()?;
                (0..total).find(|&i| node_focus_label(store, at(i)) == Some(active_id))
            });
        let next_idx = match cur_idx {
            Some(idx) if !shift => (idx + 1) % total,
            Some(idx) => (idx + total - 1) % total,
            None if !shift => 0,
            None => total - 1,
        };
        let next_node = at(next_idx);
        let label = label_for_node(store, next_node);
        self.active_node = Some(next_node);
        self.active_dom_id = node_authored_dom_id(store, next_node).map(str::to_owned);
        self.active_label = Some(label.clone());
        FocusTrapAction::FocusChanged(label)
    }
}

/// Called with the store, the root of the container, and whether it is open.
type OnFocusTrapSync = dyn Fn(&NodeStore, NodeId, bool);

/// Zero-node trailing [`View`] placed as the final child of a modal container (`Dialog`, `Sheet`)
/// so focus activation/deactivation inspects the live [`NodeStore`] via `MountCx::on_post_mount`
/// immediately after all children (including reactive `Show` branches) have committed.
pub struct LiveFocusTrapSync {
    open: CopyProp<bool>,
    root_ref: NodeRef,
    on_sync: Box<OnFocusTrapSync>,
}

impl LiveFocusTrapSync {
    /// Creates a trailing zero-node sync hook invoking `on_sync(store, root_node, is_open)`.
    pub fn new(
        open: CopyProp<bool>,
        root_ref: NodeRef,
        on_sync: impl Fn(&NodeStore, NodeId, bool) + 'static,
    ) -> Self {
        Self {
            open,
            root_ref,
            on_sync: Box::new(on_sync),
        }
    }
}

impl View for LiveFocusTrapSync {
    fn mount(self, cx: &mut MountCx<'_>, _target: &mut ChildTarget<'_>) {
        let scope = current_scope_id();
        let open = self.open;
        let root_ref = self.root_ref;
        let on_sync: Rc<OnFocusTrapSync> = Rc::from(self.on_sync);

        let init_open = nativeview_reactive::untrack(|| open.get());
        let on_sync_init = Rc::clone(&on_sync);
        cx.on_post_mount(move |tx| {
            if let Some(root) = root_ref.peek() {
                (on_sync_init)(tx.store(), root, init_open);
            }
        });

        if open.is_reactive() {
            let mut initialized = true;
            create_effect_with_payload_in_scope(scope, move |payload| {
                let is_open = open.get();
                if initialized {
                    initialized = false;
                    return;
                }
                let on_sync_eff = Rc::clone(&on_sync);
                let _ = with_mount_cx(payload, |cx| {
                    cx.on_post_mount(move |tx| {
                        if let Some(root) = root_ref.peek() {
                            (on_sync_eff)(tx.store(), root, is_open);
                        }
                    });
                });
            });
        }
    }
}
