<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-context-menu`

[![crates.io](https://img.shields.io/crates/v/nativeview-context-menu.svg)](https://crates.io/crates/nativeview-context-menu)
[![docs.rs](https://docs.rs/nativeview-context-menu/badge.svg)](https://docs.rs/nativeview-context-menu)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/context-menu) · [API Reference](https://docs.rs/nativeview-context-menu) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/context-menu)

Declarative native context menu schema (`nv.context_menu`), flat [`ContextMenuSpec`](https://docs.rs/nativeview-context-menu/latest/nativeview_context_menu/?search=ContextMenuSpec) and
[`ContextMenuDeferred`](https://docs.rs/nativeview-context-menu/latest/nativeview_context_menu/?search=ContextMenuDeferred) resources, [`ContextMenuEvent`](https://docs.rs/nativeview-context-menu/latest/nativeview_context_menu/?search=ContextMenuEvent) ABI, and shared visual policy
([`policy::CONTEXT_MENU_POLICY`](https://docs.rs/nativeview-context-menu/latest/nativeview_context_menu/?search=policy%3A%3ACONTEXT_MENU_POLICY)) for [Native View Engine](https://docs.rs/nativeview).

`nativeview-context-menu` is a pure-spec capability module with zero backend or UI-kit
dependencies. Attach [`ContextMenu`](https://docs.rs/nativeview-context-menu/latest/nativeview_context_menu/?search=ContextMenu) to any live host view node to bind platform-native
context menus:
- iOS / iPadOS / visionOS: `UIContextMenuInteraction` + `UIContextMenuInteractionDelegate`
  (`UIAction`, `UIMenu`, `UIDeferredMenuElement`, `MenuElementSize`, tinted SF Symbol icons via
  `MenuIconRenderingMode`, custom/targeted [`PreviewConfig`](https://docs.rs/nativeview-context-menu/latest/nativeview_context_menu/?search=PreviewConfig), interactive [`MenuAccessory`](https://docs.rs/nativeview-context-menu/latest/nativeview_context_menu/?search=MenuAccessory) views
  with `AccessoryEdge::Auto`, `StretchTarget`/`StretchScreen`, and `AccessoryTransition`)
- macOS: AppKit `NSMenu` / `NSMenuItem` with submenus, subtitles, tri-state checkmarks, and right-click popup
- SwiftUI: `.contextMenu` modifier with nested `Menu` and preview support
- Web: `contextmenu` + touch long-press with top-layer `popover="manual"` `role="menu"` and roving focus
- Android & Compose: `PopupMenu` and Material 3 `DropdownMenu`
- Linux GTK4 (`GtkPopoverMenu` / `GMenu`), Qt 6 (`QMenu`), Windows (`TrackPopupMenuEx`),
  Flutter, Skia, and TUI.

See the guides in `packages/modules/context-menu/docs/` for `view!` integration
(`PresentationPolicy`), preview configuration, deferred loading, and headless testing.

# Quickstart

```rust
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::{
    ContextMenu, ContextMenuEvent, ContextMenuEventBufExt, ContextMenuEventData,
    ContextMenuItem, ContextMenuSpec, ContextMenuValue, MenuAction, MenuItemState,
    MenuSubmenu, decode_context_menu_event, read_context_menu_spec,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut tx = store.tx();
let card = tx.create();
tx.set_children(NodeId::ROOT, &[card]);

let spec = ContextMenuSpec::new(vec![
    MenuAction::new(1, "Pin")
        .icon("pin")
        .state(MenuItemState::On)
        .into(),
    MenuSubmenu::new(
        2,
        "Share",
        vec![MenuAction::new(3, "Copy Link").icon("link").into()],
    )
    .into(),
    ContextMenuItem::Separator,
    MenuAction::new(4, "Delete").icon("trash").destructive().into(),
])
.title("Card Actions");

ContextMenuValue {
    spec: Some(spec),
    deferred_resolution: None,
    disabled: false,
    label: "Card context menu".to_owned(),
    dismiss_revision: 0,
}
.write(&mut tx, card);
tx.edit::<ContextMenu>(card).listen(ContextMenuEvent::Action);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<ContextMenu>(card).expect("context menu row");
let view = read_context_menu_spec(&store, row.spec()).expect("spec view");
assert_eq!(view.title(), "Card Actions");
assert_eq!(view.items().len(), 4);

let mut events = EventBatchBuf::new();
events.push_context_menu_action(SurfaceId::ROOT, card, TimestampUs(100), 4);
let validated = events.as_validated();
assert_eq!(
    decode_context_menu_event(&validated.get(0).expect("event")),
    Some(ContextMenuEventData::Action { item_id: 4 })
);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
