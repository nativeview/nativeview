# `nativeview-context-menu`

Declarative native context menu schema (`nv.context_menu`), flat `ContextMenuSpec` and `ContextMenuDeferred` resources, `ContextMenuEvent` ABI, and shared visual policy (`CONTEXT_MENU_POLICY`) for [Native View Engine](https://nativeview.org).

`nativeview-context-menu` attaches a context menu declaratively to any live host view node while keeping the target node's children and layout untouched:

- **iOS / iPadOS / visionOS**: `UIContextMenuInteraction` + `UIContextMenuInteractionDelegate` (`UIAction`, `UIMenu`, `UIDeferredMenuElement`, custom preview `UIViewController`, auxiliary preview overlay)
- **macOS**: AppKit `NSMenu` / `NSMenuItem` (submenus, subtitles, tri-state checkmarks, destructive styling, right-click popup)
- **SwiftUI**: `.contextMenu` modifier with nested `Menu` and preview support
- **Web**: `contextmenu` + touch long-press with top-layer `popover="manual"` `role="menu"` and roving keyboard focus
- **Android Views & Compose**: `PopupMenu` and Material 3 `DropdownMenu`
- **Desktop & Cross-Platform**: GTK4 (`GtkPopoverMenu` / `GMenu`), Qt 6 (`QMenu`), Windows (`TrackPopupMenuEx`), Flutter, Skia, and TUI

## Quickstart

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
    MenuAction::new(1, "Pin").icon("pin").state(MenuItemState::On).into(),
    MenuSubmenu::new(2, "Share", vec![MenuAction::new(3, "Copy Link").into()]).into(),
    ContextMenuItem::Separator,
    MenuAction::new(4, "Delete").icon("trash").destructive().into(),
])
.title("Card Actions");

ContextMenuValue {
    spec: Some(spec),
    deferred_resolution: None,
    disabled: false,
    label: "Card context menu".to_owned(),
}
.write(&mut tx, card);
tx.edit::<ContextMenu>(card).listen(ContextMenuEvent::Action);
tx.commit_into(&mut ChangeSet::default());

let row = store.try_row::<ContextMenu>(card).expect("context menu row");
let view = read_context_menu_spec(&store, row.spec()).expect("spec view");
assert_eq!(view.title(), "Card Actions");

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
