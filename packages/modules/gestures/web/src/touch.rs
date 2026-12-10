//! CSS `touch-action` for gesture nodes: the browser decides from it, before any script runs,
//! which touch movements it scrolls or zooms natively and which it delivers as pointer events.

use nativeview_gestures::{GestureTable, derived_touch_action};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Interaction, TouchAction};

/// The `touch-action` value the gesture row of `node` sets: `None` without a row, without
/// [`GestureNodeFlags::AUTO_TOUCH_ACTION`], when the derived action is `auto`, or when the node
/// sets `Interaction::touch_action` itself (the core already writes that one).
///
/// [`GestureNodeFlags::AUTO_TOUCH_ACTION`]: nativeview_gestures::GestureNodeFlags::AUTO_TOUCH_ACTION
pub fn gesture_touch_action(store: &NodeStore, node: NodeId) -> Option<&'static str> {
    let row = store.try_row::<GestureTable>(node)?;
    let explicit = store
        .try_row::<Interaction>(node)
        .is_some_and(|i| i.touch_action() != TouchAction::AUTO);
    if explicit {
        return None;
    }
    derived_touch_action(row.flags()).css()
}

/// Appends `touch-action:<value>;` for `node` (see [`gesture_touch_action`]).
pub fn write_touch_action_css(store: &NodeStore, node: NodeId, out: &mut String) {
    if let Some(value) = gesture_touch_action(store, node) {
        out.push_str("touch-action:");
        out.push_str(value);
        out.push(';');
    }
}
