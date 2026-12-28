//! Unstyled compound ContextMenu primitive (`context_menu::{Root, Trigger, Content, Item,
//! CheckboxItem, Sub, SubTrigger, SubContent, Group, Label, Separator, Preview, Accessory,
//! Deferred}`) backed by `nv.context_menu` (`nativeview-context-menu`) and
//! [`crate::PresentationPolicy`].
//!
//! - When resolved to [`crate::PresentationMode::Native`] or
//!   [`crate::PresentationMode::NativePopup`], [`Trigger`] attaches the `nv.context_menu` table,
//!   encoded [`ContextMenuSpec`] (`nv.res.context_menu_spec`), optional [`ContextMenuDeferred`]
//!   (`nv.res.context_menu_deferred`), `dismiss_revision`, and all [`ContextMenuEvent`] listeners
//!   directly onto the trigger node.
//! - When resolved to [`crate::PresentationMode::Custom`], [`Content`], [`Preview`], and
//!   [`Accessory`] render an accessible viewport-clamped overlay stack with roving focus
//!   (`ArrowUp`/`ArrowDown`/`Home`/`End`/`Escape`), submenu hover / `ArrowRight`/`ArrowLeft`,
//!   `data-destructive`, `HIDDEN` filtering, and tri-state `CheckboxItem` (`aria-checked`).

mod content;
mod corridor;
mod extras;
mod items;
mod layout;
mod level;
mod state;
#[cfg(test)]
mod highlight_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod tests;
mod view;

pub use nativeview_context_menu::{
    decode_context_menu_event, read_context_menu_deferred, read_context_menu_spec,
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, AccessoryTransition,
    ContextMenu as ContextMenuTable, ContextMenuDeferred, ContextMenuEvent,
    ContextMenuEventBufExt, ContextMenuEventData, ContextMenuItem, ContextMenuSpec,
    ContextMenuValue, DeferredResolution, MenuAccessory, MenuAction, MenuActionAttributes,
    MenuElementSize, MenuIconRenderingMode, MenuItemState, MenuSubmenu, MenuSubmenuOptions,
    PreviewCommitStyle, PreviewConfig, PreviewSize,
};

pub use extras::{Accessory, Deferred, Preview};
pub use items::{CheckboxItem, Group, Item, Label, Separator, Sub, SubContent, SubTrigger};
pub use state::{
    resolve_context_menu_deferred, use_context_menu_dismiss, use_context_menu_item_active,
    use_context_menu_presentation, use_context_menu_preview_config, DeferredState,
};
pub use content::Content;
pub use view::{Root, Trigger};
