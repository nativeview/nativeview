//! The rows of a [`VirtualGrid2D`] in a browser. The cells of one are in two layers, so it names them.

use std::collections::BTreeMap;

use nativeview_accessibility::TableSemantics;
use nativeview_reactive::ReadSignal;
use nativeview_store::NodeId;
use nativeview_style::{PlatformKind, scoped_runtime_platform_kind};
use nativeview_tables::tables::{Accessibility, AriaRelations, AriaRole, DebugId, Layout};
use nativeview_view::{AriaProps, IntoAnyView, Node};
use nativeview_virtual_list::{
    AriaConfig, Grid2DControllerConfig, RecycledCell, RowContent, VirtualGrid2D, VirtualGrid2DController,
};

use super::support::Host;

/// Who names the cells.
#[derive(Clone, Copy, PartialEq)]
enum Names {
    /// The grid does.
    Grid,
    /// What is in the cells does.
    Cells,
    Nobody,
}

/// A grid of 400 by 400 pixels with 1,000 by 20 cells, and a header and a first column that stay.
fn grid(names: Names) -> Host {
    Host::new(move || {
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
        let grid = VirtualGrid2D::builder()
            .controller(ctrl)
            .viewport_width_override(400.0)
            .viewport_height_override(400.0)
            .test_id("grid")
            .render_recycled_cell(|slot: RecycledCell| {
                let name = move || slot.in_use().map(|cell| format!("{}-{}", cell.row, cell.col));
                Node::new().test_id(name).into_any_view()
            });
        match names {
            Names::Grid => grid.aria(AriaConfig::grid("Numbers")).build().into_any_view(),
            Names::Cells => grid
                .row_semantics(|row: ReadSignal<Option<usize>>| {
                    AriaProps::new().level(move || row.get().map(|row| (row % 3 + 1) as u8))
                })
                .build()
                .into_any_view(),
            Names::Nobody => grid.build().into_any_view(),
        }
    })
}

fn index(store: &nativeview_store::NodeStore, node: NodeId) -> (u32, u32) {
    let row = store.try_row::<TableSemantics>(node);
    row.map_or((0, 0), |row| (row.row_index().raw(), row.col_index().raw()))
}

/// The cells that every row names, by the number of the row, and the order of the rows.
fn rows(host: &Host) -> (BTreeMap<u32, Vec<String>>, Vec<u32>) {
    let store = host.surface.store();
    let named: BTreeMap<String, NodeId> = store
        .live_nodes()
        .filter_map(|node| Some((store.try_row::<DebugId>(node)?.id().to_owned(), node)))
        .filter(|(name, _)| name.starts_with("grid-slot-"))
        .collect();
    let canvas = host.find("grid-canvas");
    let layer = store.children(store.parent(canvas).expect("the grid"))[1];
    let (mut found, mut order) = (BTreeMap::new(), Vec::new());
    for &node in store.children(layer) {
        let row = store.try_row::<Accessibility>(node).expect("a row");
        assert_eq!(row.role(), Some(AriaRole::Row));
        if store.try_row::<Layout>(node).is_some_and(|row| row.display() == nativeview_tables::tables::Display::None) {
            continue;
        }
        let owns = store.resource::<AriaRelations>(row.relations()).expect("its cells").owns().to_owned();
        let cells = owns.split(' ').map(|name| {
            let slot = named.get(name).expect("a cell with this name");
            store.try_row::<DebugId>(store.children(*slot)[0]).expect("a cell").test_id().to_owned()
        });
        let number = index(store, node).0;
        order.push(number);
        assert!(found.insert(number, cells.collect()).is_none(), "{number} twice");
    }
    (found, order)
}

/// Every cell on the screen belongs to exactly one row, and that is its own. Returns the order of the rows.
fn check(host: &Host, y: f32) -> Vec<u32> {
    let (rows, order) = rows(host);
    let numbers: Vec<u32> = rows.keys().copied().collect();
    assert!(numbers[0] == 1 && numbers.len() >= 10, "{numbers:?}");
    // Below the header are the rows that the scroll position asks for, and some before them.
    assert!((y / 40.0 - numbers[1] as f32).abs() <= 2.0, "{y}: {numbers:?}");
    for (row, cells) in &rows {
        assert_eq!(cells[0], format!("{}-0", row - 1), "the first column");
        assert!(cells.len() >= 5, "{cells:?}");
        let place = |cell: &String| -> (u32, usize) {
            let (row, column) = cell.split_once('-').expect("a row and a column");
            (row.parse().expect("a row"), column.parse().expect("a column"))
        };
        let columns: Vec<usize> = cells.iter().map(|cell| place(cell).1).collect();
        assert!(columns.is_sorted(), "{columns:?}");
        assert!(cells.iter().all(|cell| place(cell).0 == row - 1), "{row}: {cells:?}");
    }
    order
}

#[test]
fn a_row_names_its_cells_wherever_they_are() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    for names in [Names::Grid, Names::Cells] {
        let mut host = grid(names);
        check(&host, 0.0);
        let scroller = host.find("grid");
        for (x, y) in [(0.0, 41.0), (0.0, 400.0), (730.0, 400.0), (730.0, 20_000.0), (0.0, 0.0)] {
            host.scroll(scroller, x, y);
            host.settle();
            check(&host, y);
            // Nothing moves in the tree while people scroll. After that, screen readers go from the top to the bottom.
            host.rest();
            let order = check(&host, y);
            assert!(order.is_sorted(), "{order:?}");
        }
    }
}

/// While people scroll, the nodes of rows are used again, as those of cells are.
#[test]
fn rows_stay_mounted() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let mut host = grid(Names::Cells);
    let scroller = host.find("grid");
    let nodes = |host: &Host| {
        let store = host.surface.store();
        let mut nodes = store.children(store.children(scroller)[1]).to_vec();
        nodes.sort_unstable();
        nodes
    };
    for step in 0..10_u8 {
        host.scroll(scroller, 0.0, f32::from(step) * 130.0);
    }
    let before = nodes(&host);
    for step in 0..40_u8 {
        host.scroll(scroller, 0.0, 4_000.0 + f32::from(step) * 130.0);
    }
    assert_eq!(nodes(&host), before);
}

#[test]
fn the_app_says_what_a_row_is_beyond_its_number() {
    let _web = scoped_runtime_platform_kind(PlatformKind::Web);
    let mut host = grid(Names::Cells);
    let levels = |host: &Host| -> Vec<(u32, Option<u8>)> {
        let store = host.surface.store();
        let layer = store.children(host.find("grid"))[1];
        let rows = store.children(layer).iter().map(|node| {
            (index(store, *node).0, store.try_row::<Accessibility>(*node).expect("a row").level())
        });
        rows.filter(|(row, _)| *row > 0).collect()
    };
    let is_right = |(row, level): &(u32, Option<u8>)| u32::from(level.expect("a level")) == (row - 1) % 3 + 1;
    assert!(levels(&host).iter().all(is_right));
    let scroller = host.find("grid");
    host.scroll(scroller, 0.0, 8_050.0);
    let after = levels(&host);
    assert!(after.len() > 8 && after.iter().all(is_right), "{after:?}");
}

/// Everywhere, a grid that names its cells also says where they are: only some of them are mounted.
#[test]
fn cells_say_where_they_are() {
    let host = grid(Names::Grid);
    let store = host.surface.store();
    let scroller = host.find("grid");
    let size = store.try_row::<TableSemantics>(scroller).map(|row| (row.row_count(), row.col_count()));
    assert_eq!(size, Some((1_000, 20)));
    let cell = store.parent(host.find("4-2")).expect("its row");
    assert_eq!(index(store, cell), (5, 3));
}

/// Other hosts read these numbers. A node without a size would be a stop for their screen readers.
#[test]
fn only_browsers_need_rows() {
    for (platform, names) in
        [(PlatformKind::Ios, Names::Grid), (PlatformKind::Macos, Names::Cells), (PlatformKind::Web, Names::Nobody)]
    {
        let _platform = scoped_runtime_platform_kind(platform);
        let host = grid(names);
        let store = host.surface.store();
        let rows = store.live_nodes().filter(|node| {
            store.try_row::<Accessibility>(*node).is_some_and(|row| row.role() == Some(AriaRole::Row))
        });
        assert_eq!(rows.count(), 0);
        let named = store.live_nodes().filter(|node| {
            store.try_row::<DebugId>(*node).is_some_and(|row| row.id().starts_with("grid-slot-"))
        });
        assert_eq!(named.count(), 0);
    }
}
