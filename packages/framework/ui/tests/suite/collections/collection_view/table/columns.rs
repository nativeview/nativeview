//! Sorting, moving, resizing and hiding columns.

use nativeview_interop::traits::{HostToolkit, PointerKind, ReducedMotion};
use nativeview_store::Length;
use nativeview_tables::tables::Layout;

use super::*;

/// The view people see now, which is what they would save.
fn spec(sheet: &mut Grid) -> ViewSpec {
    sheet.act(|table| table.spec().peek())
}

fn sorts(sheet: &mut Grid) -> Vec<(String, Order)> {
    spec(sheet).sort.into_iter().map(|sort| (sort.field, sort.order)).collect()
}

fn fields(sheet: &mut Grid) -> Vec<String> {
    sheet.act(|table| table.fields())
}

/// Width and height of the box that the grid gives a cell.
fn size_of_slot(sheet: &Grid, cell: NodeId) -> (f32, f32) {
    let store = sheet.surface.store();
    let slot = store.parent(cell).and_then(|slot| store.try_row::<Layout>(slot)).expect("the cell is in a slot");
    // The columns end with a part of a pixel.
    let pixels = |length: Length| {
        (0..20_000).map(|at| at as f32 / 16.0).find(|at| Length::points(*at) == length).expect("a length in pixels")
    };
    (pixels(slot.width()), pixels(slot.height()))
}

/// How wide a column is.
fn width(sheet: &Grid, column: usize) -> f32 {
    let head = sheet.node(&format!("deals-head-{column}"));
    size_of_slot(sheet, head).0
}

fn menu(sheet: &mut Grid, item: &str) {
    let node = sheet.node(&format!("deals-menu-item-{item}"));
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 0.0, 0.0));
    sheet.wait(30);
}

#[test]
fn a_click_on_the_header_sorts() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.click("deals-head-2", 1, NONE);
    assert_eq!(sorts(&mut sheet), [("amount".into(), Order::Ascending)]);
    sheet.click("deals-head-2", 1, NONE);
    assert_eq!(sorts(&mut sheet), [("amount".into(), Order::Descending)]);
    assert_eq!(sheet.text("deals-cell-0-0"), "E");
    sheet.click("deals-head-1", 1, SHIFT);
    assert_eq!(sorts(&mut sheet), [("amount".into(), Order::Descending), ("stage".into(), Order::Ascending)]);
    assert_eq!((sheet.text("deals-head-2"), sheet.text("deals-head-1")), ("Amount1".into(), "Stage2".into()));
    sheet.click("deals-head-2", 1, NONE);
    assert_eq!(sorts(&mut sheet).len(), 0, "the third click ends it");
    assert_eq!(sheet.cursor(), None, "the header has no cells");
}

#[test]
fn a_column_is_dragged_elsewhere() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount", "closes"]));
    // Columns begin at 0, 216, 348 and 460.
    sheet.pull("deals-head-1", (280.0, 16.0), &[(290.0, 16.0), (420.0, 18.0)]);
    assert!(sheet.has("deals-place"));
    sheet.release(420.0, 18.0);
    assert!(!sheet.has("deals-place"));
    assert_eq!(fields(&mut sheet), ["title", "amount", "stage", "closes"]);
    let node = sheet.node("deals-head-2");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 420.0, 18.0));
    assert_eq!(sorts(&mut sheet), [], "the end of a drag is no click");

    // Back to the front, also past the edge.
    sheet.pull("deals-head-2", (400.0, 16.0), &[(300.0, 16.0), (-40.0, 200.0)]);
    sheet.release(-40.0, 200.0);
    assert_eq!(fields(&mut sheet), ["stage", "title", "amount", "closes"]);
    sheet.pull("deals-head-0", (50.0, 16.0), &[(300.0, 16.0), (2_000.0, 16.0)]);
    sheet.release(2_000.0, 16.0);
    assert_eq!(fields(&mut sheet), ["title", "amount", "closes", "stage"]);
}

#[test]
fn a_column_stays_if_it_is_dropped_beside_itself_or_the_drag_is_lost() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount", "closes"]));
    let before = fields(&mut sheet);
    sheet.pull("deals-head-1", (280.0, 16.0), &[(340.0, 16.0)]);
    assert!(!sheet.has("deals-place"), "it goes nowhere from here");
    sheet.release(340.0, 16.0);
    assert_eq!(fields(&mut sheet), before);

    sheet.pull("deals-head-1", (280.0, 16.0), &[(500.0, 16.0)]);
    sheet.pointer("deals-grid", InteractionEvent::PointerCancel, 500.0, 16.0, NONE);
    assert!(!sheet.has("deals-place"));
    sheet.pull("deals-head-1", (280.0, 16.0), &[(500.0, 16.0)]);
    sheet.key("deals-grid", "Escape");
    sheet.release(500.0, 16.0);
    assert_eq!(fields(&mut sheet), before);

    // Hidden by somebody else meanwhile, it does not come back.
    sheet.pull("deals-head-1", (280.0, 16.0), &[(500.0, 16.0)]);
    sheet.act(|table| table.hide("stage"));
    sheet.release(500.0, 16.0);
    assert_eq!(fields(&mut sheet), ["title", "amount", "closes"]);
}

#[test]
fn the_edge_of_a_column_makes_it_wider() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount", "closes"]));
    assert_eq!([0, 1, 2].map(|column| width(&sheet, column)), [216.0, 132.0, 112.0]);
    assert_eq!(width(&sheet, 3), 900.0 - 460.0, "the last one takes the room that is left");

    let edge = "deals-edge-1";
    sheet.pointer(edge, InteractionEvent::PointerDown, 345.0, 16.0, NONE);
    sheet.pointer(edge, InteractionEvent::PointerMove, 385.0, 16.0, NONE);
    assert_eq!(width(&sheet, 1), 172.0, "it follows the pointer");
    assert!(spec(&mut sheet).layout.options.is_empty(), "and is only kept at the end");
    sheet.pointer(edge, InteractionEvent::PointerUp, 385.0, 16.0, NONE);
    assert_eq!(spec(&mut sheet).layout.width("stage"), Some(172.0));
    assert_eq!((width(&sheet, 1), width(&sheet, 3)), (172.0, 900.0 - 500.0));
    let node = sheet.node(edge);
    sheet.send(|batch, at| batch.push_press_with_detail(SurfaceId::ROOT, node, at, 385.0, 16.0, 1));
    assert_eq!(sorts(&mut sheet), [], "the edge does not sort");

    // Not narrower than a column can be.
    sheet.pointer(edge, InteractionEvent::PointerDown, 385.0, 16.0, NONE);
    sheet.pointer(edge, InteractionEvent::PointerMove, 0.0, 16.0, NONE);
    assert_eq!(width(&sheet, 1), 48.0);
    sheet.pointer(edge, InteractionEvent::PointerCancel, 0.0, 16.0, NONE);
    assert_eq!(width(&sheet, 1), 172.0, "nothing changes if the pointer is lost");

    // A double click gives it back its first width. A click alone does not keep one.
    sheet.click(edge, 2, NONE);
    assert_eq!(spec(&mut sheet).layout.width("stage"), None);
    assert_eq!(width(&sheet, 1), 132.0);
    sheet.click("deals-edge-0", 1, NONE);
    assert_eq!(spec(&mut sheet).layout.width("title"), None);

    // The last one no longer fills the room once people chose its width.
    sheet.pointer("deals-edge-3", InteractionEvent::PointerDown, 898.0, 16.0, NONE);
    sheet.pointer("deals-edge-3", InteractionEvent::PointerMove, 798.0, 16.0, NONE);
    assert_eq!(width(&sheet, 3), 340.0);
}

#[test]
fn a_column_can_be_hidden_while_its_edge_is_dragged() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.pointer("deals-edge-1", InteractionEvent::PointerDown, 345.0, 16.0, NONE);
    sheet.pointer("deals-edge-1", InteractionEvent::PointerMove, 445.0, 16.0, NONE);
    assert_eq!(width(&sheet, 1), 232.0);
    sheet.act(|table| table.hide("stage"));
    assert_eq!(fields(&mut sheet), ["title", "amount"]);
    // It has its usual width when it is back.
    sheet.act(|table| table.show("stage", 1));
    assert_eq!(width(&sheet, 1), 132.0);
}

#[test]
fn the_menu_does_what_the_pointer_does() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.click("deals-cell-0-1", 1, NONE);
    sheet.key("deals-grid", "Alt+ArrowDown");
    assert!(sheet.has("deals-menu-item-sort-down"));
    menu(&mut sheet, "sort-down");
    assert_eq!(sorts(&mut sheet), [("stage".into(), Order::Descending)]);
    assert!(!sheet.has("deals-menu-item-hide"), "it closes");
    sheet.key("deals-grid", "Alt+ArrowDown");
    menu(&mut sheet, "sort-none");
    assert_eq!(sorts(&mut sheet), []);

    sheet.key("deals-grid", "Alt+ArrowDown");
    menu(&mut sheet, "right");
    assert_eq!(fields(&mut sheet), ["title", "amount", "stage"]);
    assert!(sheet.has("deals-menu-item-left"), "people can go on");
    menu(&mut sheet, "right");
    assert_eq!(fields(&mut sheet), ["title", "amount", "stage"]);
    menu(&mut sheet, "left");
    menu(&mut sheet, "left");
    assert_eq!(fields(&mut sheet), ["stage", "title", "amount"]);
    menu(&mut sheet, "wider");
    assert_eq!(spec(&mut sheet).layout.width("stage"), Some(156.0));
    menu(&mut sheet, "narrower");
    menu(&mut sheet, "width");
    assert_eq!(spec(&mut sheet).layout.width("stage"), None);
    menu(&mut sheet, "hide");
    assert_eq!(fields(&mut sheet), ["title", "amount"]);

    // Right click, on the first one.
    let node = sheet.node("deals-head-0");
    sheet.send(|batch, at| batch.push_context_menu(SurfaceId::ROOT, node, at, 20.0, 10.0));
    menu(&mut sheet, "show-closes");
    assert_eq!(fields(&mut sheet), ["title", "closes", "amount"]);
}

/// It is the only thing that takes keys while it is open, and the table goes on where it was.
#[test]
fn the_menu_has_the_keys() {
    let asks = |sheet: &Grid, id: &str| {
        let store = sheet.surface.store();
        store.try_row::<Interaction>(sheet.node(id)).expect(id).focus_request()
    };
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.click("deals-cell-1-1", 1, NONE);
    let table_before = asks(&sheet, "deals-grid");
    sheet.key("deals-grid", "Alt+ArrowDown");
    assert_ne!(asks(&sheet, "deals-menu"), Default::default(), "it takes the focus");
    assert_eq!(active(&sheet).as_deref(), Some("sort-up"));
    sheet.key("deals-menu", "ArrowDown");
    assert_eq!(active(&sheet).as_deref(), Some("sort-down"));
    // A host can still send some to the table.
    for key in ["ArrowDown", "Enter", "x", "Delete", "Meta+a", "Meta+Enter", "Meta+Backspace"] {
        sheet.key("deals-grid", key);
        assert_eq!((sheet.cursor(), sheet.range(), sheet.edited()), (Some(at(1, 1)), Some((at(1, 1), at(1, 1))), None), "{key}");
        assert_eq!(sheet.count(), 5, "{key}");
    }
    assert!(sheet.has("deals-menu-item-hide"));
    sheet.key("deals-menu", "Enter");
    sheet.wait(30);
    assert_eq!(sorts(&mut sheet), [("stage".into(), Order::Descending)]);
    assert!(!sheet.has("deals-menu-item-hide"));
    assert_ne!(asks(&sheet, "deals-grid"), table_before, "the focus goes back");
    // The record is somewhere else now, and the cursor went with it.
    let cursor = sheet.cursor();
    assert_ne!(cursor, Some(at(1, 1)));

    for key in ["Escape", "GoBack", "Tab"] {
        let before = asks(&sheet, "deals-grid");
        sheet.key("deals-grid", "Alt+ArrowDown");
        sheet.key("deals-menu", key);
        sheet.wait(30);
        assert!(!sheet.has("deals-menu-item-hide"), "{key}");
        assert_ne!(asks(&sheet, "deals-grid"), before, "{key}");
        assert_eq!(sheet.cursor(), cursor, "{key}");
    }
}

#[test]
fn a_column_is_not_wider_than_it_can_be() {
    let is_off = |sheet: &Grid, item: &str| sheet.tag(&format!("deals-menu-item-{item}")).contains("aria-disabled=\"true\"");
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.click("deals-cell-0-1", 1, NONE);
    sheet.act(|table| table.resize("stage", Some(60.0)));
    sheet.key("deals-grid", "Alt+ArrowDown");
    assert!(!is_off(&sheet, "narrower"));
    menu(&mut sheet, "narrower");
    assert_eq!(spec(&mut sheet).layout.width("stage"), Some(48.0));
    assert!(is_off(&sheet, "narrower") && !is_off(&sheet, "wider"));
    sheet.act(|table| table.resize("stage", Some(1_190.0)));
    menu(&mut sheet, "wider");
    assert_eq!(spec(&mut sheet).layout.width("stage"), Some(1_200.0));
    assert!(is_off(&sheet, "wider") && !is_off(&sheet, "narrower"));
}

/// The item that the keys are at in the menu.
fn active(sheet: &Grid) -> Option<String> {
    let tag = sheet.tag("deals-menu");
    let (_, id) = tag.split_once("aria-activedescendant=\"deals-menu-item-")?;
    Some(id.split_once('"')?.0.to_owned())
}

/// People press Enter until it goes no further. One time too many is nothing else.
#[test]
fn a_step_at_its_limit_does_not_become_another_item() {
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.click("deals-cell-0-1", 1, NONE);
    sheet.act(|table| table.resize("stage", Some(1_160.0)));
    sheet.key("deals-grid", "Alt+ArrowDown");
    while active(&sheet).as_deref() != Some("wider") {
        sheet.key("deals-menu", "ArrowDown");
    }
    for width in [1_184.0, 1_200.0, 1_200.0, 1_200.0] {
        sheet.key("deals-menu", "Enter");
        sheet.wait(30);
        assert_eq!(spec(&mut sheet).layout.width("stage"), Some(width));
        assert!(sheet.has("deals-menu-item-hide") && sorts(&mut sheet).is_empty());
    }
    assert_eq!(active(&sheet), None);
    // The arrows go on from there.
    sheet.key("deals-menu", "ArrowDown");
    assert_eq!(active(&sheet).as_deref(), Some("narrower"));
    sheet.key("deals-menu", "Enter");
    assert_eq!(spec(&mut sheet).layout.width("stage"), Some(1_176.0));
}

/// The menu of another column starts again, with the focus.
#[test]
fn an_open_menu_goes_to_another_column() {
    let asks = |sheet: &Grid| sheet.surface.store().try_row::<Interaction>(sheet.node("deals-menu")).unwrap().focus_request();
    let mut sheet = Grid::show(seeing(&["title", "stage", "amount"]));
    sheet.click("deals-cell-0-1", 1, NONE);
    sheet.key("deals-grid", "Alt+ArrowDown");
    sheet.key("deals-menu", "ArrowDown");
    assert_eq!(active(&sheet).as_deref(), Some("sort-down"));
    let (asked, head) = (asks(&sheet), sheet.node("deals-head-2"));
    sheet.send(|batch, at| batch.push_context_menu(SurfaceId::ROOT, head, at, 400.0, 10.0));
    assert_ne!(asks(&sheet), asked);
    assert_eq!(active(&sheet).as_deref(), Some("sort-up"));
    sheet.key("deals-menu", "Enter");
    assert_eq!(sorts(&mut sheet), [("amount".into(), Order::Ascending)]);
}

/// A finger needs more room than a mouse, and takes it from nothing else.
#[test]
fn small_things_are_large_enough_for_a_finger() {
    let reaches = |kind: PointerKind| {
        let mut sheet = Grid::new(ViewSpec { nest: Some("parent".into()), ..seeing(&["title", "done"]) }, move |table| {
            let touch = TraitOverrides::new().with::<PointerKind>(kind);
            TraitScope::new(touch, CollectionView::builder().table(table).test_id("deals").build()).into_any_view()
        });
        sheet.act(|table| table.set(&"b".into(), "parent", &EntityValue::Ref("a".into())));
        sheet.click("deals-cell-0-1", 1, NONE);
        // Only a mouse drags the edge of a column. A finger on a title scrolls, and the menu makes the column wider.
        assert_eq!(sheet.has("deals-edge-1"), kind == PointerKind::Fine);
        ["deals-open-0", "deals-knob"].map(|id| {
            sheet.surface.store().try_row::<Interaction>(sheet.node(id)).map_or(0, |row| row.hit_outset_left())
        })
    };
    assert_eq!(reaches(PointerKind::Fine), [6, 8]);
    assert_eq!(reaches(PointerKind::Coarse), [11, 18]);
}

/// Only a column that is sorted can be sorted no more. This would move everything below it in a menu that fades out.
#[test]
fn a_menu_stays_as_it_is_while_it_closes() {
    let mut sheet = Grid::new(seeing(&["title", "stage"]), |table| {
        let motion = TraitOverrides::new().with::<HostToolkit>(HostToolkit::Skia).with::<ReducedMotion>(false);
        TraitScope::new(motion, CollectionView::builder().table(table).test_id("deals").build()).into_any_view()
    });
    sheet.key("deals-grid", "Alt+ArrowDown");
    let node = sheet.node("deals-menu-item-sort-down");
    sheet.send(|batch, at| batch.push_press(SurfaceId::ROOT, node, at, 0.0, 0.0));
    assert_eq!(sorts(&mut sheet), [("title".into(), Order::Descending)]);
    assert!(sheet.has("deals-menu-item-hide") && !sheet.has("deals-menu-item-sort-none"));
    // Opened again before it is gone, it is up to date.
    sheet.key("deals-grid", "Alt+ArrowDown");
    assert!(sheet.has("deals-menu-item-sort-none"));
}

#[test]
fn a_finger_opens_the_menu_and_the_last_column_cannot_be_hidden() {
    let mut sheet = Grid::show(seeing(&["title"]));
    sheet.tap("deals-head-0");
    assert_eq!(sorts(&mut sheet), []);
    assert!(sheet.has("deals-menu-item-sort-up"));
    menu(&mut sheet, "hide");
    assert_eq!(fields(&mut sheet), ["title"]);
    // Somebody else hides the column while its menu is open.
    sheet.act(|table| {
        table.show("stage", 1);
        table.hide("title");
    });
    sheet.wait(30);
    assert!(!sheet.has("deals-menu-item-hide"));
}

#[test]
fn a_wide_first_column_scrolls_with_the_others() {
    // Together they are 1,084 pixels wide.
    let mut sheet = Grid::show(seeing(&["title", "stage", "owner", "amount", "closes", "tags", "done", "parent"]));
    sheet.resize("deals-body", 500.0, 600.0);
    sheet.scroll(580.0, 0.0);
    assert!(sheet.has("deals-cell-0-0") && !sheet.has("deals-cell-0-1"), "only the first column stays");
    sheet.act(|table| table.resize("title", Some(400.0)));
    sheet.scroll(760.0, 0.0);
    assert!(!sheet.has("deals-cell-0-0"), "it would take most of the room");
}

#[test]
fn lines_and_heights_can_be_chosen() {
    let look = Rc::new(Cell::new(None));
    let slot = Rc::clone(&look);
    let mut sheet = Grid::new(seeing(&["title", "stage"]), move |table| {
        let look = LocalSignal::new(CollectionLook::default());
        slot.set(Some(look));
        CollectionView::builder().table(table).test_id("deals").look(move || look.get()).build().into_any_view()
    });
    let look = look.get().unwrap();
    let height = |sheet: &Grid| size_of_slot(sheet, sheet.node("deals-cell-1-1")).1;
    assert_eq!(height(&sheet), 34.0);
    for (rows, pixels) in [(RowSize::Compact, 28.0), (RowSize::Roomy, 42.0)] {
        sheet.act(|_| look.set(CollectionLook { rows, lines: GridLines::All, ..CollectionLook::default() }));
        assert_eq!(height(&sheet), pixels);
    }
}
