//! Declarative native context menu schema (`nv.context_menu`), flat [`ContextMenuSpec`] and
//! [`ContextMenuDeferred`] resources, [`ContextMenuEvent`] ABI, and shared visual policy
//! ([`policy::CONTEXT_MENU_POLICY`]) for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-context-menu` is a pure-spec capability module with zero backend or UI-kit
//! dependencies. Attach [`ContextMenu`] to any live host view node to bind platform-native
//! context menus:
//! - iOS / iPadOS / visionOS: `UIContextMenuInteraction` + `UIContextMenuInteractionDelegate`
//!   (`UIAction`, `UIMenu`, `UIDeferredMenuElement`, `MenuElementSize`, tinted SF Symbol icons via
//!   `MenuIconRenderingMode`, custom/targeted [`PreviewConfig`], interactive [`MenuAccessory`] views
//!   with `AccessoryEdge::Auto`, `StretchTarget`/`StretchScreen`, and `AccessoryTransition`)
//! - macOS: AppKit `NSMenu` / `NSMenuItem` with submenus, subtitles, tri-state checkmarks, and right-click popup
//! - SwiftUI: `.contextMenu` modifier with nested `Menu` and preview support
//! - Web: `contextmenu` + touch long-press with top-layer `popover="manual"` `role="menu"` and roving focus
//! - Android & Compose: `PopupMenu` and Material 3 `DropdownMenu`
//! - Linux GTK4 (`GtkPopoverMenu` / `GMenu`), Qt 6 (`QMenu`), Windows (`TrackPopupMenuEx`),
//!   Flutter, Skia, and TUI.
//!
//! See the guides in `packages/modules/context-menu/docs/` for `view!` integration
//! (`PresentationPolicy`), preview configuration, deferred loading, and headless testing.
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
//! use nativeview_context_menu::{
//!     ContextMenu, ContextMenuEvent, ContextMenuEventBufExt, ContextMenuEventData,
//!     ContextMenuItem, ContextMenuSpec, ContextMenuValue, MenuAction, MenuItemState,
//!     MenuSubmenu, decode_context_menu_event, read_context_menu_spec,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let card = tx.create();
//! tx.set_children(NodeId::ROOT, &[card]);
//!
//! let spec = ContextMenuSpec::new(vec![
//!     MenuAction::new(1, "Pin")
//!         .icon("pin")
//!         .state(MenuItemState::On)
//!         .into(),
//!     MenuSubmenu::new(
//!         2,
//!         "Share",
//!         vec![MenuAction::new(3, "Copy Link").icon("link").into()],
//!     )
//!     .into(),
//!     ContextMenuItem::Separator,
//!     MenuAction::new(4, "Delete").icon("trash").destructive().into(),
//! ])
//! .title("Card Actions");
//!
//! ContextMenuValue {
//!     spec: Some(spec),
//!     deferred_resolution: None,
//!     disabled: false,
//!     label: "Card context menu".to_owned(),
//!     dismiss_revision: 0,
//! }
//! .write(&mut tx, card);
//! tx.edit::<ContextMenu>(card).listen(ContextMenuEvent::Action);
//! tx.commit_into(&mut ChangeSet::default());
//!
//! let row = store.try_row::<ContextMenu>(card).expect("context menu row");
//! let view = read_context_menu_spec(&store, row.spec()).expect("spec view");
//! assert_eq!(view.title(), "Card Actions");
//! assert_eq!(view.items().len(), 4);
//!
//! let mut events = EventBatchBuf::new();
//! events.push_context_menu_action(SurfaceId::ROOT, card, TimestampUs(100), 4);
//! let validated = events.as_validated();
//! assert_eq!(
//!     decode_context_menu_event(&validated.get(0).expect("event")),
//!     Some(ContextMenuEventData::Action { item_id: 4 })
//! );
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod codec;
mod events;
pub mod icons;
pub mod policy;
mod preview;
mod session;
pub mod stack;
#[cfg(test)]
mod tests;
mod tree;
mod types;
mod wire;

use nativeview_abi::{
    EventBatchBuf, EventFlags, Key64, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_store::{NodeStore, NvTable, Res, ResourceId, Str};

pub use session::{MenuPopup, MenuSession, sync_active_popup};
pub use stack::{
    AccessoryPlacementInput, DEFAULT_ACCESSORY_SIZE, DEFAULT_ACCESSORY_STACK_GAP,
    DEFAULT_MENU_SIZE, DEFAULT_PREVIEW_SIZE, DEFAULT_STACK_GAP, MenuStackInput, MenuStackLayout,
    StackRect, compute_menu_stack,
};
pub use tree::{
    MenuNode, MenuRowKind, active_level, active_level_with_size, build_menu_nodes, submenu_title,
    find_submenu_children, find_submenu_children_with_size, flatten_menu_level,
    flatten_menu_level_sized,
};
pub use codec::{
    ContextMenuAccessoriesIter, ContextMenuAccessoriesView, ContextMenuAccessoryRef,
    ContextMenuDeferredView, ContextMenuElementRef, ContextMenuItemsIter, ContextMenuItemsView,
    ContextMenuSpecView,
};
pub use types::{
    AccessoryAlignment, AccessoryDelayMs, AccessoryEdge, AccessoryLocation, AccessoryTransition,
    DeferredMenuId,
    CONTEXT_MENU_ACCESSORY_ALIGNMENT_CENTER, CONTEXT_MENU_ACCESSORY_ALIGNMENT_END,
    CONTEXT_MENU_ACCESSORY_ALIGNMENT_START, CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_SCREEN,
    CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_TARGET, CONTEXT_MENU_ACCESSORY_EDGE_AUTO,
    CONTEXT_MENU_ACCESSORY_EDGE_BOTTOM, CONTEXT_MENU_ACCESSORY_EDGE_LEADING,
    CONTEXT_MENU_ACCESSORY_EDGE_TOP, CONTEXT_MENU_ACCESSORY_EDGE_TRAILING,
    CONTEXT_MENU_ACCESSORY_LOCATION_MENU, CONTEXT_MENU_ACCESSORY_LOCATION_PREVIEW,
    CONTEXT_MENU_ACCESSORY_TRANSITION_FADE, CONTEXT_MENU_ACCESSORY_TRANSITION_FADE_SCALE,
    CONTEXT_MENU_ACCESSORY_TRANSITION_NONE, CONTEXT_MENU_ACCESSORY_TRANSITION_SLIDE,
    CONTEXT_MENU_ACCESSORY_WORDS, CONTEXT_MENU_ELEMENT_ACTION, CONTEXT_MENU_ELEMENT_DEFERRED,
    CONTEXT_MENU_ELEMENT_SEPARATOR, CONTEXT_MENU_ELEMENT_SIZE_DEFAULT,
    CONTEXT_MENU_ELEMENT_SIZE_LARGE, CONTEXT_MENU_ELEMENT_SIZE_MEDIUM,
    CONTEXT_MENU_ELEMENT_SIZE_SMALL, CONTEXT_MENU_ELEMENT_SUBMENU,
    CONTEXT_MENU_ICON_RENDERING_AUTOMATIC, CONTEXT_MENU_ICON_RENDERING_HIERARCHICAL,
    CONTEXT_MENU_ICON_RENDERING_MONOCHROME, CONTEXT_MENU_ICON_RENDERING_MULTICOLOR,
    CONTEXT_MENU_ITEM_STATE_MIXED, CONTEXT_MENU_ITEM_STATE_OFF, CONTEXT_MENU_ITEM_STATE_ON,
    CONTEXT_MENU_MAX_ACCESSORIES, CONTEXT_MENU_MAX_DEFERRED_ENTRIES, CONTEXT_MENU_MAX_DEPTH,
    CONTEXT_MENU_MAX_ITEMS, CONTEXT_MENU_MAX_STR_BYTES, CONTEXT_MENU_MAX_TRANSITION_DELAY_MS,
    CONTEXT_MENU_PREVIEW_COMMIT_DISMISS, CONTEXT_MENU_PREVIEW_COMMIT_POP,
    CONTEXT_MENU_PREVIEW_SIZE_INHERIT, CONTEXT_MENU_PREVIEW_SIZE_STRETCH,
    CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES, CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW,
    CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR, CONTEXT_MENU_SPEC_HEADER_WORDS,
    CONTEXT_MENU_WIRE_POLICY, CONTEXT_MENU_WIRE_VERSION, ContextMenuDeferred, ContextMenuEvent,
    ContextMenuEventData, ContextMenuItem, ContextMenuSpec, DeferredResolution, MenuAccessory,
    MenuAction, MenuActionAttributes, MenuElementSize, MenuIconRenderingMode, MenuItemState,
    MenuSubmenu, MenuSubmenuOptions, PreviewCommitStyle, PreviewConfig, PreviewSize,
};

/// Declarative native context menu attachment table (`nv.context_menu`).
///
/// Priority `0` (modifier): attaches a native context menu to any live host view node while
/// preserving its children and visual rendering.
#[derive(NvTable)]
#[nv_table(
    name = "nv.context_menu",
    storage = "sparse",
    flags = "publish",
    events = ContextMenuEvent
)]
pub struct ContextMenu {
    /// Flat encoded menu tree, preview configuration, and [`MenuAccessory`] descriptors
    /// (`nv.res.context_menu_spec`).
    #[effect(paint, semantics)]
    pub spec: Res<ContextMenuSpec>,
    /// Optional flat encoded deferred menu resolution payload (`nv.res.context_menu_deferred`),
    /// populated by Rust after receiving [`ContextMenuEvent::DeferredRequest`].
    #[effect(paint, semantics)]
    pub deferred_resolution: Res<ContextMenuDeferred>,
    /// Whether the context menu interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Accessible fallback label for assistive technologies.
    #[effect(paint, semantics)]
    pub label: Str,
    /// Monotonic revision bumped by the app to programmatically dismiss an active native context
    /// menu (for example after activating an interactive [`MenuAccessory`]).
    #[effect(paint, semantics)]
    pub dismiss_revision: u32,
}

/// Reads an `nv.res.context_menu_spec` flat resource from `store` with zero heap allocations.
#[inline]
pub fn read_context_menu_spec(
    store: &NodeStore,
    id: ResourceId,
) -> Option<ContextMenuSpecView<'_>> {
    if id.is_none() {
        return None;
    }
    store.resource::<ContextMenuSpec>(id)
}

/// Reads an `nv.res.context_menu_deferred` flat resource from `store` with zero heap allocations.
#[inline]
pub fn read_context_menu_deferred(
    store: &NodeStore,
    id: ResourceId,
) -> Option<ContextMenuDeferredView<'_>> {
    if id.is_none() {
        return None;
    }
    store.resource::<ContextMenuDeferred>(id)
}

/// Decodes a [`ValidatedEvent`] targeting [`ContextMenu::KEY`] into [`ContextMenuEventData`].
#[inline]
pub fn decode_context_menu_event(ev: &ValidatedEvent<'_>) -> Option<ContextMenuEventData> {
    let kind = ev.as_event::<ContextMenuEvent>(ContextMenu::KEY)?;
    Some(match kind {
        ContextMenuEvent::Action => ContextMenuEventData::Action {
            item_id: ev.payload()[0],
        },
        ContextMenuEvent::WillOpen => ContextMenuEventData::WillOpen,
        ContextMenuEvent::DidOpen => ContextMenuEventData::DidOpen,
        ContextMenuEvent::WillClose => ContextMenuEventData::WillClose,
        ContextMenuEvent::DidClose => ContextMenuEventData::DidClose,
        ContextMenuEvent::DeferredRequest => ContextMenuEventData::DeferredRequest {
            deferred_id: ev.payload()[0],
        },
        ContextMenuEvent::PreviewCommit => ContextMenuEventData::PreviewCommit,
    })
}

/// Extension helpers for emitting [`ContextMenuEvent`] records into an [`EventBatchBuf`].
pub trait ContextMenuEventBufExt {
    /// Appends a [`ContextMenuEvent::Action`] carrying `item_id` in `payload[0]`.
    fn push_context_menu_action(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        item_id: u32,
    );

    /// Appends a [`ContextMenuEvent::WillOpen`] event.
    fn push_context_menu_will_open(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    );

    /// Appends a [`ContextMenuEvent::DidOpen`] event.
    fn push_context_menu_did_open(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    );

    /// Appends a [`ContextMenuEvent::WillClose`] event.
    fn push_context_menu_will_close(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    );

    /// Appends a [`ContextMenuEvent::DidClose`] event.
    fn push_context_menu_did_close(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    );

    /// Appends a [`ContextMenuEvent::DeferredRequest`] carrying `deferred_id` in `payload[0]`.
    fn push_context_menu_deferred_request(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        deferred_id: u32,
    );

    /// Appends a [`ContextMenuEvent::PreviewCommit`] event.
    fn push_context_menu_preview_commit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    );
}

impl ContextMenuEventBufExt for EventBatchBuf {
    #[inline]
    fn push_context_menu_action(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        item_id: u32,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: ContextMenu::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [item_id, 0, 0, 0, 0, 0],
            },
            ContextMenuEvent::Action,
            &[],
        );
    }

    #[inline]
    fn push_context_menu_will_open(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: ContextMenu::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            ContextMenuEvent::WillOpen,
            &[],
        );
    }

    #[inline]
    fn push_context_menu_did_open(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: ContextMenu::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            ContextMenuEvent::DidOpen,
            &[],
        );
    }

    #[inline]
    fn push_context_menu_will_close(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: ContextMenu::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            ContextMenuEvent::WillClose,
            &[],
        );
    }

    #[inline]
    fn push_context_menu_did_close(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: ContextMenu::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            ContextMenuEvent::DidClose,
            &[],
        );
    }

    #[inline]
    fn push_context_menu_deferred_request(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        deferred_id: u32,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: ContextMenu::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [deferred_id, 0, 0, 0, 0, 0],
            },
            ContextMenuEvent::DeferredRequest,
            &[],
        );
    }

    #[inline]
    fn push_context_menu_preview_commit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
    ) {
        self.push_event(
            nativeview_abi::TableEventInput {
                table: ContextMenu::KEY,
                surface,
                node,
                timestamp,
                flags: EventFlags::EMPTY,
                payload: [0; 6],
            },
            ContextMenuEvent::PreviewCommit,
            &[],
        );
    }
}

const _: () = assert!(ContextMenu::DESC.key.0 == Key64::of("nv.context_menu").0);
const _: () = assert!(ContextMenu::DESC.fields.len() == 5);
const _: () = assert!(core::mem::size_of::<ContextMenuEvent>() == 1);

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    pub mod getting_started {}

    #[doc = include_str!("../docs/items-previews-and-deferred.mdx")]
    pub mod items_previews_and_deferred {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    pub mod testing_and_platforms {}
}
