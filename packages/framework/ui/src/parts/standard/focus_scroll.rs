//! Engine-aligned tabbable subtree discovery (`focus_query`) and scope-owned host focus +
//! scroll-into-view controller for `AlertDialog`, `Breadcrumb`, and `SkipLink`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_engine::focus_query::{
    is_focusable_node, is_subtree_closed_overlay, is_subtree_disabled, is_tabbable_self,
};
use nativeview_engine::semantics::{
    SemanticStyleOracle, StaticSemanticOracle, resolve_effective_visibility_hidden,
};
use nativeview_primitives::focus::{notify_focus_scope, notify_focus_scope_restored};
use nativeview_primitives::{
    ScrollIntoViewController, ScrollIntoViewOptions, use_scroll_into_view_controller,
};
use nativeview_reactive::{
    LocalSignal, ScopeId, StoredValue, Trigger, create_effect, create_effect_with_payload_in_scope,
    current_scope_id, on_cleanup,
};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};
use nativeview_tables::tables::{DebugId, FocusRequestToken, Interaction, Overlay, OverlayFlags};
use nativeview_view::{Modifier, MountCx, with_mount_cx};

/// Best available focus identifier for `node` (`DebugId::id`, else `test_id`, else `node-<raw>`).
#[inline]
pub fn node_focus_identifier(store: &NodeStore, node: NodeId) -> String {
    if let Some(dbg) = store.try_row::<DebugId>(node) {
        if !dbg.id().is_empty() {
            return dbg.id().to_owned();
        }
        if !dbg.test_id().is_empty() {
            return dbg.test_id().to_owned();
        }
    }
    format!("node-{}", node.raw())
}

/// Collects live tabbable descendants inside `root` in document pre-order via
/// [`nativeview_engine::focus_query`] (`StaticSemanticOracle` + `is_tabbable_self`).
pub fn collect_tabbable_nodes_in_subtree(store: &NodeStore, root: NodeId) -> Vec<(NodeId, String)> {
    let (mut out, oracle) = (Vec::new(), StaticSemanticOracle);
    if !store.is_live(root)
        || oracle.is_subtree_display_none(store, root)
        || is_subtree_closed_overlay(store, root)
        || is_subtree_disabled(store, root)
    {
        return out;
    }
    let root_hidden = resolve_effective_visibility_hidden(store, &oracle, root);
    let mut stack: Vec<(NodeId, usize, bool)> = store
        .children(root)
        .iter()
        .rev()
        .map(|&id| (id, 1, root_hidden))
        .collect();
    while let Some((node, depth, parent_hidden)) = stack.pop() {
        if depth > MAX_TREE_DEPTH
            || !store.is_live(node)
            || oracle.is_display_none(store, node)
            || store
                .try_row::<Overlay>(node)
                .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
            || store
                .try_row::<Interaction>(node)
                .is_some_and(|i| i.disabled())
        {
            continue;
        }
        let eff_hidden = oracle.visibility(store, node).resolve(parent_hidden);
        if !eff_hidden && !oracle.is_inert(store, node) && is_tabbable_self(store, node) {
            out.push((node, node_focus_identifier(store, node)));
        }
        for &child in store.children(node).iter().rev() {
            stack.push((child, depth + 1, eff_hidden));
        }
    }
    out
}

/// Normalizes a skip-link target ID by stripping any leading `#` and surrounding whitespace.
#[inline]
pub fn normalize_skip_target(raw: &str) -> &str {
    raw.trim().trim_start_matches('#').trim()
}

/// Routes keyboard focus to `target_id` through the active [`crate::FocusScope`].
pub fn focus_skip_target(target_id: &str) {
    let clean = normalize_skip_target(target_id);
    if !clean.is_empty() {
        notify_focus_scope(clean);
    }
}

fn find_live_node_by_id(store: &NodeStore, target_id: &str) -> Option<NodeId> {
    let mut fallback = None;
    for node in store.live_nodes() {
        if let Some(dbg) = store.try_row::<DebugId>(node) {
            if dbg.id() == target_id {
                return Some(node);
            }
            if fallback.is_none() && dbg.test_id() == target_id {
                fallback = Some(node);
            }
        }
    }
    fallback
}

#[derive(Clone)]
enum PendingFocusScroll {
    None,
    ById {
        id: Rc<str>,
        scroll: bool,
        restored: bool,
        await_mount: bool,
    },
    FirstEligible {
        ids: Vec<Rc<str>>,
        scroll: bool,
    },
    ByNode {
        node: NodeId,
        id: Option<Rc<str>>,
        scroll: bool,
        restored: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResolveOutcome {
    Focused(NodeId),
    Ineligible,
    Missing,
}

struct FocusScrollInner {
    pending: RefCell<PendingFocusScroll>,
    targets: RefCell<Vec<(Rc<str>, NodeId)>>,
}

/// Modifier registering a dynamically mounted node under `id` on a [`FocusScrollController`].
pub struct FocusTargetRegistration {
    controller: FocusScrollController,
    id: Rc<str>,
}

impl Modifier for FocusTargetRegistration {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let controller = self.controller;
        let id = self.id;
        controller.register_node(Rc::clone(&id), node);
        on_cleanup(move || controller.unregister_node(&id, node));
        let _ = cx;
    }
}

/// Modifier dynamically rebinding a mounted node's focus-target key whenever `key` changes (e.g.
/// when a `<FormField>` swaps controllers or rebinds to a different array row).
pub struct ReactiveFocusTargetRegistration {
    controller: FocusScrollController,
    key: LocalSignal<Option<String>>,
}

impl Modifier for ReactiveFocusTargetRegistration {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let controller = self.controller;
        let key_sig = self.key;
        let prev: StoredValue<Option<Rc<str>>> = StoredValue::new(None);
        create_effect(move || {
            let next = key_sig.get().map(Rc::<str>::from);
            let old = prev.get();
            if old.as_deref() == next.as_deref() {
                return;
            }
            if let Some(ref k) = old {
                controller.unregister_node(k, node);
            }
            if let Some(ref k) = next {
                controller.register_node(Rc::clone(k), node);
            }
            prev.set(next);
        });
        on_cleanup(move || {
            if let Some(ref k) = prev.get() {
                controller.unregister_node(k, node);
            }
        });
        let _ = cx;
    }
}

/// Scope-owned controller moving repeatable host focus via edge-triggered
/// [`Interaction::focus_request`] (zero `autofocus` pollution) and composing over
/// [`ScrollIntoViewController`] so first-use pending metrics survive layout measurement delays.
#[derive(Clone, Copy)]
pub struct FocusScrollController {
    scope: ScopeId,
    inner: StoredValue<Rc<FocusScrollInner>>,
    scroll_ctrl: ScrollIntoViewController,
    trigger: Trigger,
    items_trigger: Trigger,
}

impl FocusScrollController {
    /// Creates an unwired controller; call [`Self::attach_effect`] to install the flush effect.
    pub fn new_unwired() -> Self {
        let scope = current_scope_id();
        let inner = StoredValue::new_in_scope(
            scope,
            Rc::new(FocusScrollInner {
                pending: RefCell::new(PendingFocusScroll::None),
                targets: RefCell::new(Vec::new()),
            }),
        );
        Self {
            scope,
            inner,
            scroll_ctrl: use_scroll_into_view_controller(ScrollIntoViewOptions::nearest()),
            trigger: Trigger::new_in_scope(scope),
            items_trigger: Trigger::new_in_scope(scope),
        }
    }

    /// Returns a modifier registering a dynamic child node under `id` so deferred focus requests
    /// (such as newly expanded `Breadcrumb` items) resolve immediately when the node mounts.
    pub fn register_target(self, id: impl Into<String>) -> FocusTargetRegistration {
        FocusTargetRegistration {
            controller: self,
            id: Rc::<str>::from(id.into()),
        }
    }

    /// Returns a modifier whose registered target key updates reactively whenever `key` changes.
    pub fn register_target_reactive(
        self,
        key: LocalSignal<Option<String>>,
    ) -> ReactiveFocusTargetRegistration {
        ReactiveFocusTargetRegistration {
            controller: self,
            key,
        }
    }

    fn register_node(self, id: Rc<str>, node: NodeId) {
        let should_notify = self
            .inner
            .try_with(|rc| {
                let mut list = rc.targets.borrow_mut();
                if let Some(slot) = list.iter_mut().find(|(k, _)| k.as_ref() == id.as_ref()) {
                    slot.1 = node;
                } else {
                    list.push((Rc::clone(&id), node));
                }
                matches!(
                    &*rc.pending.borrow(),
                    PendingFocusScroll::ById { id: pid, .. } if pid.as_ref() == id.as_ref()
                )
            })
            .unwrap_or(false);
        if should_notify {
            self.items_trigger.notify();
        }
    }

    fn unregister_node(self, id: &str, node: NodeId) {
        let _ = self.inner.try_with(|rc| {
            rc.targets
                .borrow_mut()
                .retain(|(k, n)| !(k.as_ref() == id && *n == node));
        });
    }

    fn lookup_registered(self, id: &str) -> Option<NodeId> {
        self.inner
            .try_with(|rc| {
                rc.targets
                    .borrow()
                    .iter()
                    .find(|(k, _)| k.as_ref() == id)
                    .map(|&(_, n)| n)
            })
            .ok()
            .flatten()
    }

    /// Installs the reactive mount-transaction effect executing queued focus/scroll requests.
    pub fn attach_effect(self) {
        let (inner, scroll_ctrl, trigger, items_trigger) = (
            self.inner,
            self.scroll_ctrl,
            self.trigger,
            self.items_trigger,
        );
        create_effect_with_payload_in_scope(self.scope, move |payload| {
            trigger.track();
            items_trigger.track();
            let req = match inner.try_with(|rc| rc.pending.borrow().clone()) {
                Ok(r) => r,
                Err(_) => return,
            };
            let mut outcome = ResolveOutcome::Missing;
            let scroll_on_focus;
            let mut keep_awaiting = false;
            match req {
                PendingFocusScroll::None => return,
                PendingFocusScroll::FirstEligible { ids, scroll } => {
                    scroll_on_focus = scroll;
                    let _ = with_mount_cx(payload, |cx| {
                        for id in &ids {
                            // Strictly scoped to this controller's registered targets (never
                            // falls back to global store lookup across sibling forms).
                            let Some(node) = self
                                .lookup_registered(id)
                                .filter(|&n| cx.tx.store().is_live(n))
                            else {
                                continue;
                            };
                            if !is_focusable_node(cx.tx.store(), &StaticSemanticOracle, node) {
                                outcome = ResolveOutcome::Ineligible;
                                continue;
                            }
                            let prev_tok = cx
                                .tx
                                .store()
                                .try_row::<Interaction>(node)
                                .map_or(FocusRequestToken::None, |i| i.focus_request());
                            cx.tx
                                .edit::<Interaction>(node)
                                .focus_request(prev_tok.next());
                            // Announce the node's real focus identity (never the internal
                            // `s:` / `a:` registration key) to the active focus scope.
                            notify_focus_scope(&node_focus_identifier(cx.tx.store(), node));
                            outcome = ResolveOutcome::Focused(node);
                            return;
                        }
                    });
                }
                PendingFocusScroll::ById {
                    id,
                    scroll,
                    restored,
                    await_mount,
                } => {
                    scroll_on_focus = scroll;
                    keep_awaiting = await_mount;
                    let _ = with_mount_cx(payload, |cx| {
                        let candidate = self
                            .lookup_registered(&id)
                            .filter(|&n| cx.tx.store().is_live(n))
                            .or_else(|| find_live_node_by_id(cx.tx.store(), &id));
                        let Some(node) = candidate else {
                            return;
                        };
                        if !is_focusable_node(cx.tx.store(), &StaticSemanticOracle, node) {
                            outcome = ResolveOutcome::Ineligible;
                            return;
                        }
                        let prev_tok = cx
                            .tx
                            .store()
                            .try_row::<Interaction>(node)
                            .map_or(FocusRequestToken::None, |i| i.focus_request());
                        cx.tx
                            .edit::<Interaction>(node)
                            .focus_request(prev_tok.next());
                        if restored {
                            notify_focus_scope_restored(&id);
                        } else {
                            notify_focus_scope(&id);
                        }
                        outcome = ResolveOutcome::Focused(node);
                    });
                }
                PendingFocusScroll::ByNode {
                    node,
                    id,
                    scroll,
                    restored,
                } => {
                    scroll_on_focus = scroll;
                    let _ = with_mount_cx(payload, |cx| {
                        if !cx.tx.store().is_live(node) {
                            return;
                        }
                        if !is_focusable_node(cx.tx.store(), &StaticSemanticOracle, node) {
                            outcome = ResolveOutcome::Ineligible;
                            return;
                        }
                        let prev_tok = cx
                            .tx
                            .store()
                            .try_row::<Interaction>(node)
                            .map_or(FocusRequestToken::None, |i| i.focus_request());
                        cx.tx
                            .edit::<Interaction>(node)
                            .focus_request(prev_tok.next());
                        if let Some(ref fid) = id {
                            if restored {
                                notify_focus_scope_restored(fid);
                            } else {
                                notify_focus_scope(fid);
                            }
                        }
                        outcome = ResolveOutcome::Focused(node);
                    });
                }
            }
            match outcome {
                ResolveOutcome::Focused(node) => {
                    let _ =
                        inner.try_with(|rc| *rc.pending.borrow_mut() = PendingFocusScroll::None);
                    if scroll_on_focus {
                        scroll_ctrl.scroll_to_node(node);
                    }
                }
                ResolveOutcome::Ineligible => {
                    let _ =
                        inner.try_with(|rc| *rc.pending.borrow_mut() = PendingFocusScroll::None);
                }
                ResolveOutcome::Missing => {
                    if !keep_awaiting {
                        let _ = inner
                            .try_with(|rc| *rc.pending.borrow_mut() = PendingFocusScroll::None);
                    }
                }
            }
        });
    }

    /// Requests focus (and optional scroll-into-view) on the live node matching `target_id`.
    pub fn focus_and_scroll_id(self, target_id: &str, scroll: bool) {
        self.queue_by_id(target_id, scroll, false, false);
    }

    /// Walks `candidate_ids` in order and focuses (plus optionally scrolls into view) the first
    /// live focusable target, skipping disabled, hidden, or unmounted entries without scrolling.
    pub fn focus_first_eligible_and_scroll(
        self,
        candidate_ids: impl IntoIterator<Item = String>,
        scroll: bool,
    ) {
        let ids: Vec<Rc<str>> = candidate_ids
            .into_iter()
            .filter_map(|raw| {
                let clean = normalize_skip_target(&raw);
                (!clean.is_empty()).then(|| Rc::<str>::from(clean))
            })
            .collect();
        if ids.is_empty() {
            return;
        }
        let _ = self.inner.try_with(|rc| {
            *rc.pending.borrow_mut() = PendingFocusScroll::FirstEligible { ids, scroll };
        });
        self.trigger.notify();
    }

    /// Requests focus on `target_id`, retaining the request until a dynamically mounted row
    /// registers if it is not yet mounted in the store.
    pub fn focus_and_scroll_id_awaiting(self, target_id: &str, scroll: bool) {
        self.queue_by_id(target_id, scroll, false, true);
    }

    /// Requests restored focus on the live node matching `target_id` (suppresses tooltip reopen).
    pub fn restore_focus_id(self, target_id: &str) {
        self.queue_by_id(target_id, false, true, false);
    }

    fn queue_by_id(self, target_id: &str, scroll: bool, restored: bool, await_mount: bool) {
        let clean = normalize_skip_target(target_id);
        if clean.is_empty() {
            return;
        }
        let _ = self.inner.try_with(|rc| {
            *rc.pending.borrow_mut() = PendingFocusScroll::ById {
                id: Rc::<str>::from(clean),
                scroll,
                restored,
                await_mount,
            };
        });
        self.trigger.notify();
    }

    /// Requests focus directly on `node` (works even when `node` has no `DebugId`).
    pub fn focus_node(self, node: NodeId, id: Option<&str>) {
        let _ = self.inner.try_with(|rc| {
            *rc.pending.borrow_mut() = PendingFocusScroll::ByNode {
                node,
                id: id.map(Rc::<str>::from),
                scroll: false,
                restored: false,
            };
        });
        self.trigger.notify();
    }
}

/// Creates and immediately attaches a scope-owned [`FocusScrollController`].
pub fn use_focus_and_scroll_controller() -> FocusScrollController {
    let ctrl = FocusScrollController::new_unwired();
    ctrl.attach_effect();
    ctrl
}
