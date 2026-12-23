//! Context menu event ABI enum (`ContextMenuEvent`) and typed payload (`ContextMenuEventData`).

use nativeview_abi::{EventEnum, NvAbi};

/// Events emitted by the [`crate::ContextMenu`] table (`nv.context_menu`).
///
/// Inline payload word `payload[0]` carries:
/// - `item_id` for [`ContextMenuEvent::Action`]
/// - `deferred_id` for [`ContextMenuEvent::DeferredRequest`]
/// - `0` for lifecycle and preview-commit events
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvContextMenuEvent", c_prefix = "NV_CONTEXT_MENU_EVENT_")]
pub enum ContextMenuEvent {
    /// User activated a menu action (`payload[0] = item_id`).
    Action = 0,
    /// Context menu is about to open.
    WillOpen = 1,
    /// Context menu finished opening.
    DidOpen = 2,
    /// Context menu is about to close.
    WillClose = 3,
    /// Context menu finished closing.
    DidClose = 4,
    /// Host requests dynamic items for a deferred placeholder (`payload[0] = deferred_id`).
    DeferredRequest = 5,
    /// User committed (tapped) the lifted preview.
    PreviewCommit = 6,
}

/// Decoded typed event payload for [`ContextMenuEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextMenuEventData {
    /// User selected action `item_id`.
    Action {
        /// Identifier of the activated [`crate::MenuAction`].
        item_id: u32,
    },
    /// Menu is about to open.
    WillOpen,
    /// Menu finished opening.
    DidOpen,
    /// Menu is about to close.
    WillClose,
    /// Menu finished closing.
    DidClose,
    /// Host requests resolved elements for `deferred_id`.
    DeferredRequest {
        /// Identifier of the [`crate::ContextMenuItem::Deferred`] placeholder.
        deferred_id: u32,
    },
    /// User tapped the lifted preview.
    PreviewCommit,
}
