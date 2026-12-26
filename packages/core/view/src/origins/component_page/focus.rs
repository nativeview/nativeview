//! Modal overlay registration and `wasm32` `Tab` / `Shift+Tab` focus trap for the Component Page.
//!
//! Native hosts (Skia `DesktopSession`, etc.) natively trap `Tab` / `Shift+Tab` inside any open
//! `OverlayLayer::Modal` via `traverse_focus`, so the overlay does NOT cancel `Tab` on native
//! targets. On `wasm32` (where a plain `div` modal does not use `<dialog>.showModal()`),
//! [`handle_overlay_tab`] wraps `Tab` strictly within the overlay and clears `autofocus` once
//! DOM focus lands so every subsequent wrap triggers a guaranteed `false -> true` transition.

use core::cell::Cell;

#[cfg(target_arch = "wasm32")]
use nativeview_abi::ValidatedEvent;
#[cfg(target_arch = "wasm32")]
use nativeview_engine::is_tabbable_self;
#[cfg(target_arch = "wasm32")]
use nativeview_engine::semantics::{SemanticStyleOracle, StaticSemanticOracle};
use nativeview_store::{NodeId, Transaction};
#[cfg(target_arch = "wasm32")]
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Interaction, Overlay, OverlayFlags, OverlayLayer};
#[cfg(target_arch = "wasm32")]
use nativeview_tables::tables::DebugId;

#[cfg(target_arch = "wasm32")]
use super::cells::INERT_PREVIEW_TEST_ID;
use crate::context::MountCx;
#[cfg(target_arch = "wasm32")]
use crate::events::EventCx;
use crate::modifier::Modifier;

/// Shared focus-trap state for one mounted Component Page overlay instance.
pub(super) struct OverlayFocusState {
    /// Currently focused (or most recently trapped) node inside the overlay (`wasm32`).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(super) active: Cell<Option<NodeId>>,
    /// Next target awaiting programmatic `autofocus` handoff on `wasm32`.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(super) pending_focus: Cell<Option<NodeId>>,
    /// Set once a focus event confirms browser focus landed, requesting `autofocus` cleanup so
    /// future wraps back to this node always observe a `false -> true` transition (`wasm32`).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(super) clear_autofocus: Cell<bool>,
    /// Tracks whether any node inside the overlay currently holds `Interaction::autofocus == true`.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(super) has_autofocus: Cell<bool>,
}

impl Default for OverlayFocusState {
    fn default() -> Self {
        Self {
            active: Cell::new(None),
            pending_focus: Cell::new(None),
            clear_autofocus: Cell::new(false),
            has_autofocus: Cell::new(true),
        }
    }
}

impl OverlayFocusState {
    /// Records that `node` received focus inside the overlay (`wasm32`: schedules one-shot
    /// `autofocus(false)` cleanup so later Tab wraps always trigger a clean `false -> true` edge).
    #[cfg(target_arch = "wasm32")]
    pub(super) fn note_focused(&self, node: NodeId, wake: &dyn Fn()) {
        self.active.set(Some(node));
        if self.has_autofocus.get() {
            self.clear_autofocus.set(true);
            wake();
        }
    }
}

/// Attaches a `Focus` observer on `wasm32` so browser focus moves clear stale `autofocus(true)`.
#[cfg(target_arch = "wasm32")]
pub(super) fn track_wasm_focus(
    node: crate::node::Node,
    focus_state: &std::rc::Rc<OverlayFocusState>,
    wake: &std::rc::Rc<dyn Fn()>,
) -> crate::node::Node {
    let fs = std::rc::Rc::clone(focus_state);
    let w = std::rc::Rc::clone(wake);
    node.on_focus(move |cx| fs.note_focused(cx.current_target(), &*w))
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn track_wasm_focus(
    node: crate::node::Node,
    _focus_state: &std::rc::Rc<OverlayFocusState>,
    _wake: &std::rc::Rc<dyn Fn()>,
) -> crate::node::Node {
    node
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
/// `overlay_root` in document pre-order (`wasm32` modal Tab wrap).
#[cfg(target_arch = "wasm32")]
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

/// Handles `Tab` / `Shift+Tab` on `wasm32`, wrapping focus strictly among the overlay's tabbable
/// controls without letting browser focus escape into the inert app behind the backdrop.
#[cfg(target_arch = "wasm32")]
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
    focus_state.clear_autofocus.set(false);
    wake();
}

/// Applies queued `wasm32` Tab focus moves or post-focus `autofocus(false)` cleanup.
/// No-op on native targets where the engine's `OverlayLayer::Modal` `traverse_focus` handles Tab.
pub(super) fn apply_pending_overlay_focus(
    tx: &mut Transaction<'_>,
    overlay_root: NodeId,
    focus_state: &OverlayFocusState,
) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (tx, overlay_root, focus_state);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let next = focus_state.pending_focus.take();
        let do_clear = focus_state.clear_autofocus.replace(false);
        if next.is_none() && !do_clear {
            return;
        }
        if !tx.store().is_live(overlay_root) {
            return;
        }
        let mut stack = vec![overlay_root];
        let mut to_clear = Vec::new();
        while let Some(id) = stack.pop() {
            if !tx.store().is_live(id) {
                continue;
            }
            if Some(id) != next
                && tx.store().try_row::<Interaction>(id).is_some_and(|i| i.autofocus())
            {
                to_clear.push(id);
            }
            for &child in tx.store().children(id) {
                stack.push(child);
            }
        }
        for id in to_clear {
            tx.edit::<Interaction>(id).autofocus(false);
        }
        if let Some(target) = next
            && tx.store().is_live(target)
        {
            tx.edit::<Interaction>(target).autofocus(true);
            focus_state.has_autofocus.set(true);
        } else {
            focus_state.has_autofocus.set(false);
        }
    }
}
