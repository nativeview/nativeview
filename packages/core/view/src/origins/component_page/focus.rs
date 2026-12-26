//! Modal overlay registration and `Tab` / `Shift+Tab` focus trap for the Component Page overlay.

use core::cell::Cell;

use nativeview_abi::ValidatedEvent;
use nativeview_engine::is_tabbable_self;
use nativeview_engine::semantics::{SemanticStyleOracle, StaticSemanticOracle};
use nativeview_store::{NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{DebugId, Interaction, Overlay, OverlayFlags, OverlayLayer};

use super::cells::INERT_PREVIEW_TEST_ID;
use crate::context::MountCx;
use crate::events::EventCx;
use crate::modifier::Modifier;

/// Shared focus-trap state for one mounted Component Page overlay instance.
#[derive(Default)]
pub(super) struct OverlayFocusState {
    /// Currently focused (or most recently trapped) node inside the overlay.
    pub(super) active: Cell<Option<NodeId>>,
    /// Next target awaiting programmatic `autofocus` handoff on the upcoming reconcile pass.
    pub(super) pending_focus: Cell<Option<NodeId>>,
}

pub(super) struct FocusableTab0 {
    pub(super) autofocus: bool,
    pub(super) modal_overlay: bool,
}

impl Modifier for FocusableTab0 {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let mut ia = cx.tx.edit::<Interaction>(node).focusable(true).tab_index(Some(0));
        if self.autofocus {
            ia = ia.autofocus(true);
        }
        if self.modal_overlay {
            let _ = ia.global_key_target(true);
            cx.tx
                .edit::<Overlay>(node)
                .layer(OverlayLayer::Modal)
                .options(
                    OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM | OverlayFlags::CLOSE_ON_ESCAPE,
                );
            cx.events.add_global_key_target(node);
        }
    }
}

/// Collects live, connected, visible, enabled, non-inert tabbable nodes strictly inside
/// `overlay_root` in document pre-order.
pub(super) fn collect_overlay_tabbable(store: &NodeStore, overlay_root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    if !store.is_live(overlay_root) {
        return out;
    }
    let mut stack: Vec<NodeId> = store.children(overlay_root).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if !store.is_live(id)
            || !store.is_connected(id)
            || StaticSemanticOracle.is_display_none(store, id)
            || store
                .try_row::<Overlay>(id)
                .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
            || store.try_row::<Interaction>(id).is_some_and(|i| i.disabled())
            || store
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == INERT_PREVIEW_TEST_ID)
        {
            continue;
        }
        if is_tabbable_self(store, id) {
            out.push(id);
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

/// Handles `Tab` / `Shift+Tab` inside the Component Page modal overlay, wrapping focus strictly
/// among the overlay's tabbable controls (calling `prevent_default()` and `stop_propagation()` so
/// neither Web nor native hosts can escape Tab focus into the inert app behind the backdrop).
pub(super) fn handle_overlay_tab(
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
    overlay_root: NodeId,
    focus_state: &OverlayFocusState,
    wake: &dyn Fn(),
) {
    let tabbable = collect_overlay_tabbable(cx.store(), overlay_root);
    let next = if tabbable.is_empty() {
        overlay_root
    } else {
        let shift = cx.event().shift();
        let cur = if tabbable.contains(&cx.target()) {
            Some(cx.target())
        } else {
            focus_state.active.get().filter(|id| tabbable.contains(id))
        };
        let len = tabbable.len();
        match (cur.and_then(|c| tabbable.iter().position(|&n| n == c)), shift) {
            (Some(i), false) => tabbable[(i + 1) % len],
            (Some(i), true) => tabbable[(i + len - 1) % len],
            (None, false) => tabbable[0],
            (None, true) => tabbable[len - 1],
        }
    };
    cx.prevent_default();
    cx.stop_propagation();
    focus_state.active.set(Some(next));
    focus_state.pending_focus.set(Some(next));
    wake();
}

/// Applies any queued programmatic focus move from [`handle_overlay_tab`] by transferring
/// `Interaction::autofocus` strictly to the wrapped target node (which drives DOM `.focus()` in
/// Web's Step-8 autofocus pass as well as Skia/Headless focus recovery).
pub(super) fn apply_pending_overlay_focus(
    tx: &mut Transaction<'_>,
    overlay_root: NodeId,
    focus_state: &OverlayFocusState,
) {
    let Some(next) = focus_state.pending_focus.take() else {
        return;
    };
    if !tx.store().is_live(overlay_root) || !tx.store().is_live(next) {
        return;
    }
    // Clear previous `autofocus` inside the overlay so transitioning `next` to `true` fires a
    // clean `false -> true` edge on Web (`pending_autofocus`).
    let mut stack = vec![overlay_root];
    let mut to_clear = Vec::new();
    while let Some(id) = stack.pop() {
        if !tx.store().is_live(id) {
            continue;
        }
        if id != next && tx.store().try_row::<Interaction>(id).is_some_and(|i| i.autofocus()) {
            to_clear.push(id);
        }
        for &child in tx.store().children(id) {
            stack.push(child);
        }
    }
    for id in to_clear {
        tx.edit::<Interaction>(id).autofocus(false);
    }
    tx.edit::<Interaction>(next).autofocus(true);
}
