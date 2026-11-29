//! Pure pointer event encoding, ancestor-chain lookup, and disabled-subtree capture helpers
//! shared by [`super::pointer`].

use nve_abi::{EventFlags, InteractionEvent, NodeId};
use nve_store::NodeStore;
use nve_tables::tables::{DebugId, Interaction, PointerCaptureMode};
use winit::event::MouseButton;
use winit::keyboard::ModifiersState;

#[inline]
pub(super) fn mouse_button_code(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::Back => 3,
        MouseButton::Forward => 4,
        MouseButton::Other(n) => n.min(u16::from(u8::MAX)) as u8,
    }
}

#[inline]
pub(super) fn button_mask(button: u8) -> u16 {
    match button {
        0 => 1 << 0,
        1 => 1 << 2,
        2 => 1 << 1,
        3 => 1 << 3,
        4 => 1 << 4,
        _ => 0,
    }
}

#[inline]
pub(super) fn pointer_flags(mods: ModifiersState, button: u8, extra: EventFlags) -> EventFlags {
    (EventFlags::from_modifiers(
        mods.super_key(),
        mods.control_key(),
        mods.shift_key(),
        mods.alt_key(),
        false,
    ) | extra)
        .with_pointer_button(button)
}

pub(super) fn is_subtree_disabled(store: &NodeStore, start: NodeId) -> bool {
    let mut cur = start;
    for _ in 0..nve_layout::MAX_TREE_DEPTH {
        if store
            .try_row::<Interaction>(cur)
            .is_some_and(|i| i.disabled())
        {
            return true;
        }
        let Some(parent) = store.parent(cur) else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    false
}

pub(super) fn find_capture_target(store: &NodeStore, start: NodeId) -> Option<NodeId> {
    if is_subtree_disabled(store, start) {
        return None;
    }
    let mut cur = start;
    for _ in 0..nve_layout::MAX_TREE_DEPTH {
        if let Some(inter) = store.try_row::<Interaction>(cur)
            && inter.capture_mode() == PointerCaptureMode::OnPrimaryDown
        {
            return Some(cur);
        }
        let Some(parent) = store.parent(cur) else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    None
}

#[inline]
pub(super) fn has_direct_listener(store: &NodeStore, id: NodeId, ev: InteractionEvent) -> bool {
    store
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.listeners().contains(ev))
}

pub(super) fn any_ancestor(
    store: &NodeStore,
    start: NodeId,
    mut pred: impl FnMut(NodeId) -> bool,
) -> bool {
    let mut cur = start;
    for _ in 0..nve_layout::MAX_TREE_DEPTH {
        if pred(cur) {
            return true;
        }
        let Some(parent) = store.parent(cur) else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    false
}

pub(super) fn has_ancestor_listener(store: &NodeStore, start: NodeId, ev: InteractionEvent) -> bool {
    any_ancestor(store, start, |cur| has_direct_listener(store, cur, ev))
}

pub(super) fn is_node_within(store: &NodeStore, start: NodeId, ancestor: NodeId) -> bool {
    any_ancestor(store, start, |cur| cur == ancestor)
}

pub(super) fn is_within_anchor(store: &NodeStore, start: NodeId, anchor_id: &str) -> bool {
    !anchor_id.is_empty()
        && any_ancestor(store, start, |cur| {
            store
                .try_row::<DebugId>(cur)
                .is_some_and(|d| d.id() == anchor_id)
        })
}
