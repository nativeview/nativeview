//! Unstyled compound ContextMenu primitive (`context_menu::{Root, Trigger, Content, Item,
//! CheckboxItem, Sub, SubTrigger, SubContent, Group, Label, Separator, Preview,
//! AuxiliaryPreview, Deferred}`) backed by `nv.context_menu` (`nativeview-context-menu`) and
//! [`crate::PresentationPolicy`].
//!
//! - When resolved to [`crate::PresentationMode::Native`] or
//!   [`crate::PresentationMode::NativePopup`], [`Trigger`] attaches the `nv.context_menu` table,
//!   encoded [`ContextMenuSpec`] (`nv.res.context_menu_spec`), optional [`ContextMenuDeferred`]
//!   (`nv.res.context_menu_deferred`), and all [`ContextMenuEvent`] listeners directly onto the
//!   trigger node.
//! - When resolved to [`crate::PresentationMode::Custom`], [`Content`] renders an accessible
//!   positioned `OverlayLayer::Menu` surface anchored at the pointer `(x, y)` coordinates with
//!   roving focus (`ArrowUp`/`ArrowDown`/`Home`/`End`/`Escape`), submenu hover /
//!   `ArrowRight`/`ArrowLeft`, `data-destructive`, `HIDDEN` filtering, and tri-state
//!   `CheckboxItem` (`aria-checked`).

mod corridor;
mod extras;
mod items;
mod state;
#[cfg(test)]
mod tests;
mod view;

pub use nativeview_context_menu::{
    decode_context_menu_event, read_context_menu_deferred, read_context_menu_spec,
    ContextMenu as ContextMenuTable, ContextMenuDeferred, ContextMenuEvent,
    ContextMenuEventBufExt, ContextMenuEventData, ContextMenuItem, ContextMenuSpec,
    ContextMenuValue, DeferredResolution, MenuAction, MenuActionAttributes, MenuItemState,
    MenuSubmenu, MenuSubmenuOptions, PreviewCommitStyle, PreviewConfig,
};

pub use extras::{AuxiliaryPreview, Deferred, Preview};
pub use items::{CheckboxItem, Group, Item, Label, Separator, Sub, SubContent, SubTrigger};
pub use state::{
    resolve_context_menu_deferred, use_context_menu_item_active, use_context_menu_presentation,
    use_context_menu_preview_config, DeferredState,
};
pub use view::{Content, Root, Trigger};
