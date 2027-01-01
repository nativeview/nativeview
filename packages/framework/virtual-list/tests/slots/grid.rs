//! Cells of a [`VirtualGrid2D`] that stay mounted.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_tables::TestIdExt;
use nativeview_test_support::text::{TextScope, subtree_text};
use nativeview_view::{IntoAnyView, Node, Text};
use nativeview_virtual_list::{
    CellPin, Grid2DControllerConfig, RecycledCell, RowContent, VirtualGrid2D, VirtualGrid2DController,
};

use super::support::Host;

/// A grid of 400 by 400 pixels with a frozen row and a frozen column, and how often a cell was mounted.
fn grid() -> (Host, VirtualGrid2DController, Rc<Cell<usize>>) {
    let (made, mounted) = (Rc::new(Cell::new(None)), Rc::new(Cell::new(0)));
    let (slot, count) = (Rc::clone(&made), Rc::clone(&mounted));
    let host = Host::new(move || {
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 1_000,
            col_count: 20,
            default_row_height: 40.0,
            default_col_width: 100.0,
            frozen_rows: 1,
            frozen_cols: 1,
            row_content: RowContent::Exact,
            ..Grid2DControllerConfig::default()
        });
        slot.set(Some(ctrl));
        VirtualGrid2D::builder()
            .controller(ctrl)
            .viewport_width_override(400.0)
            .viewport_height_override(400.0)
            .test_id("grid")
            .render_recycled_cell(move |slot: RecycledCell| {
                count.set(count.get() + 1);
                let name = move || slot.in_use().map(|cell| format!("{:?}-{}-{}", slot.pin, cell.row, cell.col));
                let text =
                    move || slot.cell.get().map_or_else(String::new, |cell| format!("{}/{}", cell.row, cell.col));
                Node::new().test_id(name).child(Text(text)).into_any_view()
            })
            .build()
    });
    (host, made.get().expect("the controller"), mounted)
}

#[test]
fn a_recycled_cell_stays_mounted_and_follows_its_place() {
    let (mut host, _, mounted) = grid();
    let scroller = host.find("grid");
    for step in 0..20_u8 {
        host.scroll(scroller, 0.0, f32::from(step) * 130.0);
    }
    let before = mounted.get();
    for step in 0..60_u8 {
        host.scroll(scroller, 0.0, 4_000.0 + f32::from(step) * 130.0);
    }
    assert_eq!(mounted.get(), before, "a scroll mounts nothing");
    // The last scroll went to 11,670 pixels, which is in row 291. The first row and column are frozen.
    let cell = |pin: CellPin, row, column| format!("{pin:?}-{row}-{column}");
    for (id, text) in [
        (cell(CellPin::Scrollable, 295, 2), "295/2"),
        (cell(CellPin::FrozenCol, 295, 0), "295/0"),
        (cell(CellPin::FrozenRow, 0, 2), "0/2"),
        (cell(CellPin::FrozenCorner, 0, 0), "0/0"),
    ] {
        assert_eq!(subtree_text(host.surface.store(), host.find(&id), TextScope::All), text);
    }
}

#[test]
fn a_slot_that_is_not_in_use_has_no_name() {
    let (mut host, ctrl, _) = grid();
    host.surface.in_root_scope(|| ctrl.set_row_count(3));
    host.commit();
    let store = host.surface.store();
    assert!(store.find_by_test_id("Scrollable-2-1").is_some());
    assert!(store.find_by_test_id("Scrollable-3-1").is_none() && store.find_by_test_id("Scrollable-7-1").is_none());
}
