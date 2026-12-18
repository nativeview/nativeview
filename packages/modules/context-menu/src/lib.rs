//! Declarative native context menu schema (`nv.context_menu`), flat [`ContextMenuSpec`] and
//! [`ContextMenuDeferred`] resources, [`ContextMenuEvent`] ABI, and shared visual policy
//! ([`policy::CONTEXT_MENU_POLICY`]) for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-context-menu` is a pure-spec capability module with zero backend or UI-kit
//! dependencies. Attach [`ContextMenu`] to any live host view node to bind platform-native
//! context menus:
//! - iOS / iPadOS / visionOS: `UIContextMenuInteraction` + `UIContextMenuInteractionDelegate`
//!   (`UIAction`, `UIMenu`, `UIDeferredMenuElement`, custom preview `UIViewController`, auxiliary preview)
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
pub mod policy;
mod preview;
mod session;
mod tree;
mod types;

use nativeview_abi::{
    EventBatchBuf, EventFlags, Key64, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_store::{NodeStore, NvTable, Res, ResourceId, Str};

pub use session::{MenuPopup, MenuSession, sync_active_popup};
pub use tree::{
    MenuNode, MenuRowKind, active_level, build_menu_nodes, find_submenu_children, flatten_menu_level,
};
pub use codec::{
    ContextMenuDeferredView, ContextMenuElementRef, ContextMenuItemsIter, ContextMenuItemsView,
    ContextMenuSpecView,
};
pub use types::{
    ContextMenuDeferred, ContextMenuEvent, ContextMenuEventData, ContextMenuItem, ContextMenuSpec,
    DeferredResolution, MenuAction, MenuActionAttributes, MenuItemState, MenuSubmenu,
    MenuSubmenuOptions, PreviewCommitStyle, PreviewConfig, CONTEXT_MENU_ELEMENT_ACTION,
    CONTEXT_MENU_ELEMENT_DEFERRED, CONTEXT_MENU_ELEMENT_SEPARATOR, CONTEXT_MENU_ELEMENT_SUBMENU,
    CONTEXT_MENU_MAX_DEFERRED_ENTRIES, CONTEXT_MENU_MAX_DEPTH, CONTEXT_MENU_MAX_ITEMS,
    CONTEXT_MENU_MAX_STR_BYTES, CONTEXT_MENU_SPEC_FLAG_HAS_AUX_PREVIEW,
    CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW, CONTEXT_MENU_SPEC_HEADER_WORDS, CONTEXT_MENU_WIRE_POLICY,
    CONTEXT_MENU_WIRE_VERSION,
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
    /// Flat encoded menu tree, preview configuration, and auxiliary preview node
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
const _: () = assert!(ContextMenu::DESC.fields.len() == 4);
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

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, FlatResource, NodeStore};

    #[test]
    fn context_menu_roundtrip_submenus_preview_deferred_and_events() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let preview_node = tx.create();
        let aux_node = tx.create();
        let target = tx.create();
        tx.set_children(NodeId::ROOT, &[target, preview_node, aux_node]);

        let spec = ContextMenuSpec::new(vec![
            MenuAction::new(10, "Open")
                .subtitle("Open in new tab")
                .icon("arrow.up.right.square")
                .state(MenuItemState::On)
                .keeps_menu_presented()
                .into(),
            MenuSubmenu::new(
                20,
                "Sort By",
                vec![
                    MenuAction::new(21, "Name").state(MenuItemState::Mixed).into(),
                    MenuAction::new(22, "Date").disabled().into(),
                ],
            )
            .display_inline()
            .single_selection()
            .into(),
            ContextMenuItem::Separator,
            ContextMenuItem::Deferred { deferred_id: 77 },
            MenuAction::new(30, "Delete")
                .icon("trash")
                .destructive()
                .into(),
        ])
        .title("Message Actions")
        .preview(
            PreviewConfig::custom(preview_node)
                .size(280.0, 200.0)
                .border_radius(16.0)
                .commit_style(PreviewCommitStyle::Pop),
        )
        .auxiliary_preview(aux_node);

        let deferred = ContextMenuDeferred::single(
            2,
            77,
            vec![
                MenuAction::new(78, "Translate").icon("globe").into(),
                MenuAction::new(79, "Forward").hidden().into(),
            ],
        );

        ContextMenuValue {
            spec: Some(spec),
            deferred_resolution: Some(deferred),
            disabled: false,
            label: "Message menu".to_owned(),
        }
        .write(&mut tx, target);
        tx.commit_into(&mut ChangeSet::default());

        let row = store.try_row::<ContextMenu>(target).expect("context menu row");
        assert!(!row.disabled());
        assert_eq!(row.label(), "Message menu");

        let spec_view = read_context_menu_spec(&store, row.spec()).expect("spec view");
        assert_eq!(spec_view.title(), "Message Actions");
        let pv = spec_view.preview().expect("preview config");
        assert_eq!(pv.custom_node_id, Some(preview_node));
        assert_eq!(pv.width, 280.0);
        assert_eq!(pv.height, 200.0);
        assert_eq!(pv.border_radius, 16.0);
        assert_eq!(pv.commit_style, PreviewCommitStyle::Pop);
        assert_eq!(spec_view.auxiliary_preview_node_id(), Some(aux_node));

        let top: Vec<_> = spec_view.items().iter().collect();
        assert_eq!(top.len(), 5);
        match top[0] {
            ContextMenuElementRef::Action {
                id,
                title,
                subtitle,
                icon,
                attributes,
                state,
            } => {
                assert_eq!(id, 10);
                assert_eq!(title, "Open");
                assert_eq!(subtitle, Some("Open in new tab"));
                assert_eq!(icon, Some("arrow.up.right.square"));
                assert!(attributes.keeps_menu_presented());
                assert_eq!(state, MenuItemState::On);
            }
            other => unreachable!("expected action, got {other:?}"),
        }
        match top[1] {
            ContextMenuElementRef::Submenu {
                id,
                title,
                options,
                children,
                ..
            } => {
                assert_eq!(id, 20);
                assert_eq!(title, "Sort By");
                assert!(options.is_display_inline());
                assert!(options.is_single_selection());
                assert_eq!(children.len(), 2);
            }
            other => unreachable!("expected submenu, got {other:?}"),
        }
        assert_eq!(top[2], ContextMenuElementRef::Separator);
        assert_eq!(top[3], ContextMenuElementRef::Deferred { deferred_id: 77 });

        let def_view = read_context_menu_deferred(&store, row.deferred_resolution())
            .expect("deferred view");
        assert_eq!(def_view.revision(), 2);
        assert_eq!(def_view.entry_count(), 1);
        let resolved = def_view.find(77).expect("deferred 77");
        assert_eq!(resolved.len(), 2);
        assert!(def_view.find(999).is_none());

        let mut events = EventBatchBuf::new();
        events.push_context_menu_will_open(SurfaceId::ROOT, target, TimestampUs(1));
        events.push_context_menu_did_open(SurfaceId::ROOT, target, TimestampUs(2));
        events.push_context_menu_deferred_request(SurfaceId::ROOT, target, TimestampUs(3), 77);
        events.push_context_menu_action(SurfaceId::ROOT, target, TimestampUs(4), 10);
        events.push_context_menu_preview_commit(SurfaceId::ROOT, target, TimestampUs(5));
        events.push_context_menu_will_close(SurfaceId::ROOT, target, TimestampUs(6));
        events.push_context_menu_did_close(SurfaceId::ROOT, target, TimestampUs(7));
        let validated = events.as_validated();
        assert_eq!(
            decode_context_menu_event(&validated.get(0).expect("e0")),
            Some(ContextMenuEventData::WillOpen)
        );
        assert_eq!(
            decode_context_menu_event(&validated.get(1).expect("e1")),
            Some(ContextMenuEventData::DidOpen)
        );
        assert_eq!(
            decode_context_menu_event(&validated.get(2).expect("e2")),
            Some(ContextMenuEventData::DeferredRequest { deferred_id: 77 })
        );
        assert_eq!(
            decode_context_menu_event(&validated.get(3).expect("e3")),
            Some(ContextMenuEventData::Action { item_id: 10 })
        );
        assert_eq!(
            decode_context_menu_event(&validated.get(4).expect("e4")),
            Some(ContextMenuEventData::PreviewCommit)
        );
        assert_eq!(
            decode_context_menu_event(&validated.get(5).expect("e5")),
            Some(ContextMenuEventData::WillClose)
        );
        assert_eq!(
            decode_context_menu_event(&validated.get(6).expect("e6")),
            Some(ContextMenuEventData::DidClose)
        );
    }

    #[test]
    fn context_menu_validation_rejects_malformed_buffers() {
        assert!(!ContextMenuSpec::validate(&[]));
        assert!(!ContextMenuDeferred::validate(&[]));

        let sample = ContextMenuSpec::new(vec![MenuAction::new(1, "Copy").into()]);
        let mut words = Vec::new();
        assert!(sample.write_words(&mut words));
        assert!(ContextMenuSpec::validate(&words));

        // Bad version.
        let mut bad_ver = words.clone();
        bad_ver[0] = 99;
        assert!(!ContextMenuSpec::validate(&bad_ver));

        // Bad flags.
        let mut bad_flags = words.clone();
        bad_flags[1] = 0x80;
        assert!(!ContextMenuSpec::validate(&bad_flags));

        // NaN preview width.
        let mut bad_nan = words.clone();
        bad_nan[4] = f32::NAN.to_bits();
        assert!(!ContextMenuSpec::validate(&bad_nan));

        // Invalid commit style.
        let mut bad_commit = words.clone();
        bad_commit[7] = 5;
        assert!(!ContextMenuSpec::validate(&bad_commit));

        // Trailing garbage word.
        let mut extra = words.clone();
        extra.push(0);
        assert!(!ContextMenuSpec::validate(&extra));

        // Truncated buffer.
        assert!(!ContextMenuSpec::validate(&words[..words.len() - 1]));

        // Excessive nesting depth rejected cleanly on write.
        let mut deep = ContextMenuItem::Action(MenuAction::new(1, "Leaf"));
        for i in 0..=CONTEXT_MENU_MAX_DEPTH {
            deep = ContextMenuItem::Submenu(MenuSubmenu::new(100 + i as u32, "Sub", vec![deep]));
        }
        let too_deep = ContextMenuSpec::new(vec![deep]);
        let mut scratch = vec![42u32];
        assert!(!too_deep.write_words(&mut scratch));
        assert_eq!(scratch, vec![42u32]);

        // Nested Deferred inside ContextMenuDeferred rejected on both write and validate.
        let cyclic = ContextMenuDeferred::single(1, 77, vec![ContextMenuItem::Deferred { deferred_id: 77 }]);
        let mut def_scratch = vec![9u32];
        assert!(!cyclic.write_words(&mut def_scratch));
        assert_eq!(def_scratch, vec![9u32]);
        let raw_cyclic_words = [
            CONTEXT_MENU_WIRE_VERSION,
            1, // revision
            1, // entry_count
            77, // deferred_id
            1, // item_count
            CONTEXT_MENU_ELEMENT_DEFERRED,
            77, // nested deferred_id
        ];
        assert!(!ContextMenuDeferred::validate(&raw_cyclic_words));
    }
}
