use nativeview_context_menu::{ContextMenuItem, MenuItemState};

use super::spec::StableActionIds;
use crate::parts::MenuItem;

#[test]
fn stable_action_ids_and_rich_menu_items_map_to_native_spec() {
    let mut ids = StableActionIds::default();
    let initial = vec![
        MenuItem::heading("Edit"),
        MenuItem::new("copy", "Copy")
            .icon("doc.on.doc")
            .shortcut("⌘C"),
        MenuItem::checkbox("wrap", "Word Wrap", true),
        MenuItem::separator(),
        MenuItem::radio("sort_name", "Name", "sort", true),
        MenuItem::radio("sort_date", "Date", "sort", false),
        MenuItem::new("delete", "Delete").destructive(true),
    ];
    let spec = ids.sync_and_build_spec(&initial);
    assert_eq!(
        spec.items.len(),
        4,
        "heading groups section items inline; radios group inline"
    );
    let ContextMenuItem::Submenu(ref edit_sec) = spec.items[0] else {
        panic!("expected inline heading section");
    };
    assert!(
        edit_sec.options.is_display_inline()
            && edit_sec.title == "Edit"
            && edit_sec.items.len() == 2
    );
    assert!(
        matches!(edit_sec.items[0], ContextMenuItem::Action(ref a) if a.icon.as_deref() == Some("doc.on.doc") && a.subtitle.as_deref() == Some("⌘C"))
    );
    assert!(
        matches!(edit_sec.items[1], ContextMenuItem::Action(ref a) if a.state == MenuItemState::On && a.attributes.keeps_menu_presented())
    );
    assert!(matches!(spec.items[1], ContextMenuItem::Separator));
    assert!(
        matches!(spec.items[2], ContextMenuItem::Submenu(ref s) if s.options.is_single_selection() && s.items.len() == 2)
    );
    assert!(
        matches!(spec.items[3], ContextMenuItem::Action(ref a) if a.attributes.is_destructive())
    );
}
