//! Primary pointer-DOWN light dismiss over the open top layer: the one rule every host applies
//! (C++ `nve::host::TopLayerPolicy::press_outcome`, Swift `TopLayerPolicy.pressOutcome`, the Web
//! overlay runtime's emulation for overlays the browser does not dismiss itself).
//!
//! HTML "hide popovers until": walking the open overlays front to back (reverse paint order), the
//! walk stops at the first overlay that contains the press (its hit node lies within it, or the
//! point lies inside its box), at the first overlay whose *active* anchor the press lands on (the
//! anchor toggles that overlay itself; an anchor made inert by a modal above it is no anchor), and
//! at the first modal (the barrier: nothing below it sees the press). Every `light_dismiss`
//! overlay the walk passed is outside the press, so the backmost of them — and every
//! `light_dismiss` overlay above it — closes in one batch: a press outside a menu and its submenu
//! closes both, a press inside the menu closes only the submenu. A `light_dismiss` modal the press
//! is outside of closes with them; any other overlay (manual toasts, hints) is skipped and stays.
//!
//! Anchors are matched by node containment of the hit node (as the DOM's `anchor.contains(target)`),
//! never by the anchor's box: a box test claims presses on content painted over the anchor.

use nve_store::NodeId;

use super::ResolvedOverlay;

/// What a primary pointer DOWN does to the open top layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressOutcome {
    /// No overlay claims the press: normal hit-testing.
    None,
    /// Inside an open overlay (or on an active overlay anchor): normal hit-testing.
    Inside,
    /// Close [`TopLayerPress::dismissed`] (non-bubbling `close`, front to back, one batch).
    LightDismiss,
    /// Outside a modal without `light_dismiss`: the press is swallowed.
    BlockedByModal,
}

/// The decision of [`top_layer_press`] over one `overlays` slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopLayerPress {
    pub outcome: PressOutcome,
    /// [`PressOutcome::LightDismiss`]: paint index of the backmost overlay to close.
    pub dismiss_from: usize,
    /// The press must not reach anything below (a modal stopped the walk).
    pub modal_barrier: bool,
}

impl TopLayerPress {
    /// The overlays to close, front to back (children before the overlays they opened from): every
    /// `light_dismiss` overlay of the decided `overlays` from [`Self::dismiss_from`] up.
    pub fn light_dismissed<'a>(&self, overlays: &'a [ResolvedOverlay]) -> impl Iterator<Item = NodeId> + 'a {
        let from = if self.outcome == PressOutcome::LightDismiss {
            self.dismiss_from
        } else {
            overlays.len()
        };
        overlays
            .get(from..)
            .unwrap_or_default()
            .iter()
            .rev()
            .filter(|ro| ro.light_dismiss)
            .map(|ro| ro.node)
    }
}

/// Decides a primary pointer DOWN against the open `overlays` (back-to-front paint order; see the
/// module docs). `hit` is the host's hit node, `is_within(node, ancestor)` inclusive tree
/// containment, and `contains(overlay)` the (transform-aware) point-in-overlay-box test.
/// Allocation-free; O(open overlays) plus O(depth) containment walks.
pub fn top_layer_press(
    overlays: &[ResolvedOverlay],
    hit: Option<NodeId>,
    is_within: impl Fn(NodeId, NodeId) -> bool,
    contains: impl Fn(&ResolvedOverlay) -> bool,
) -> TopLayerPress {
    let within = |ov: NodeId| hit.is_some_and(|h| is_within(h, ov));
    // The hit takes input: no modal, or it lies within the topmost modal or an overlay above it.
    let hit_active = || match overlays.iter().rposition(|ro| ro.is_modal) {
        None => true,
        Some(modal) => overlays[modal..].iter().any(|ro| within(ro.node)),
    };
    let mut dismiss_from = None;
    let mut modal_barrier = false;
    let mut inside = false;
    for (i, ro) in overlays.iter().enumerate().rev() {
        if within(ro.node) || contains(ro) {
            inside = true;
            break;
        }
        if ro.is_modal {
            modal_barrier = true;
            if ro.light_dismiss {
                dismiss_from = Some(i);
            }
            break;
        }
        if ro.light_dismiss {
            if ro.anchor != NodeId::NULL && within(ro.anchor) && hit_active() {
                inside = true;
                break;
            }
            dismiss_from = Some(i);
        }
    }
    let outcome = match (dismiss_from, modal_barrier, inside) {
        (Some(_), _, _) => PressOutcome::LightDismiss,
        (None, true, _) => PressOutcome::BlockedByModal,
        (None, false, true) => PressOutcome::Inside,
        (None, false, false) => PressOutcome::None,
    };
    TopLayerPress {
        outcome,
        dismiss_from: dismiss_from.unwrap_or(overlays.len()),
        modal_barrier,
    }
}

#[cfg(test)]
#[path = "light_dismiss_tests.rs"]
mod tests;
