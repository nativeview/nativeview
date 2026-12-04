//! Pure pointer event encoding, ancestor-chain lookup, and disabled-subtree capture helpers
//! shared by [`crate::pointer`].

use nativeview_abi::{EventFlags, InteractionEvent, NodeId};
use nativeview_backend_skia::CursorKind;
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Interaction, PointerCaptureMode};
use winit::event::MouseButton;
use winit::keyboard::ModifiersState;
use winit::window::CursorIcon;

/// Translates an NV [`CursorKind`] into the corresponding native desktop `winit::window::CursorIcon`.
#[inline]
pub fn cursor_kind_to_winit(kind: CursorKind) -> CursorIcon {
    match kind {
        CursorKind::Auto | CursorKind::Default => CursorIcon::Default,
        CursorKind::Pointer => CursorIcon::Pointer,
        CursorKind::Text => CursorIcon::Text,
        CursorKind::Grab => CursorIcon::Grab,
        CursorKind::Grabbing => CursorIcon::Grabbing,
        CursorKind::NotAllowed => CursorIcon::NotAllowed,
        CursorKind::ColResize => CursorIcon::ColResize,
        CursorKind::RowResize => CursorIcon::RowResize,
        CursorKind::Move => CursorIcon::Move,
        CursorKind::Crosshair => CursorIcon::Crosshair,
        CursorKind::Progress => CursorIcon::Progress,
        CursorKind::Wait => CursorIcon::Wait,
        CursorKind::Copy => CursorIcon::Copy,
        CursorKind::Alias => CursorIcon::Alias,
    }
}

#[inline]
pub(crate) fn mouse_button_code(button: MouseButton) -> u8 {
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
pub(crate) fn button_mask(button: u8) -> u16 {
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
pub(crate) fn pointer_flags(mods: ModifiersState, button: u8, extra: EventFlags) -> EventFlags {
    (EventFlags::from_modifiers(
        mods.super_key(),
        mods.control_key(),
        mods.shift_key(),
        mods.alt_key(),
        false,
    ) | extra)
        .with_pointer_button(button)
}

pub(crate) fn find_capture_target(store: &NodeStore, start: NodeId) -> Option<NodeId> {
    if nativeview_engine::focus_query::is_subtree_disabled(store, start) {
        return None;
    }
    let mut cur = start;
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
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
pub(crate) fn has_direct_listener(store: &NodeStore, id: NodeId, ev: InteractionEvent) -> bool {
    store
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.listeners().contains(ev))
}

pub(crate) fn any_ancestor(
    store: &NodeStore,
    start: NodeId,
    mut pred: impl FnMut(NodeId) -> bool,
) -> bool {
    let mut cur = start;
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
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

pub(crate) fn has_ancestor_listener(store: &NodeStore, start: NodeId, ev: InteractionEvent) -> bool {
    any_ancestor(store, start, |cur| has_direct_listener(store, cur, ev))
}

pub(crate) fn is_node_within(store: &NodeStore, start: NodeId, ancestor: NodeId) -> bool {
    any_ancestor(store, start, |cur| cur == ancestor)
}

