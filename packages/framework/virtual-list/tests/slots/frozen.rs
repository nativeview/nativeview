//! Frozen rows and columns of a [`VirtualGrid2D`]: they lie in the scroller and stay in view while it scrolls.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, NodeId};
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::{DebugId, Display, Interaction, Layout, Position};
use nativeview_virtual_list::{
    CellCoord, CellPin, Grid2DControllerConfig, InlineDirection, RowContent, VirtualGrid2D, VirtualGrid2DController,
};

use super::support::{Host, raised};

const ROWS: usize = 1_000;
const COLUMNS: usize = 20;
/// What `Host` shows.
const VIEW: f32 = 400.0;
const ROW: f32 = 40.0;
const COLUMN: f32 = 100.0;

#[derive(Clone, Copy, Debug)]
struct Case {
    direction: InlineDirection,
    padding: f32,
    rows: usize,
    columns: usize,
}

impl Case {
    fn all() -> impl Iterator<Item = Self> {
        [InlineDirection::Ltr, InlineDirection::Rtl].into_iter().flat_map(|direction| {
            [0.0, 24.0].into_iter().flat_map(move |padding| {
                [(1, 1), (2, 1), (1, 2), (1, 0), (0, 1)]
                    .into_iter()
                    .map(move |(rows, columns)| Self { direction, padding, rows, columns })
            })
        })
    }

    fn width(self) -> f32 {
        COLUMNS as f32 * COLUMN + 2.0 * self.padding
    }

    fn height(self) -> f32 {
        ROWS as f32 * ROW + 2.0 * self.padding
    }

    fn mount(self) -> Grid {
        let made = Rc::new(Cell::new(None));
        let slot = Rc::clone(&made);
        let host = Host::new(move || {
            let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
                row_count: ROWS,
                col_count: COLUMNS,
                default_row_height: ROW,
                default_col_width: COLUMN,
                padding_top: self.padding,
                padding_bottom: self.padding,
                padding_left: self.padding,
                padding_right: self.padding,
                frozen_rows: self.rows,
                frozen_cols: self.columns,
                direction: self.direction,
                row_content: RowContent::Exact,
                ..Grid2DControllerConfig::default()
            });
            slot.set(Some(ctrl));
            VirtualGrid2D::builder()
                .controller(ctrl)
                .viewport_width_override(VIEW)
                .viewport_height_override(VIEW)
                .test_id("grid")
                .render_cell(|(cell, _): (CellCoord, CellPin)| raised(format!("{}/{}", cell.row, cell.col)))
                .build()
        });
        Grid { case: self, host, ctrl: made.get().expect("the controller") }
    }
}

struct Grid {
    case: Case,
    host: Host,
    ctrl: VirtualGrid2DController,
}

impl Grid {
    /// Scrolls as a host does: its own offset counts from the right edge where text runs from right to left.
    fn scroll(&mut self, x: f32, y: f32) {
        let scroller = self.host.find("grid");
        let x = if self.case.direction == InlineDirection::Rtl { -x } else { x };
        self.host.backend.set_scroll_offset(scroller, x, y);
        self.host.scroll(scroller, x, y);
    }

    /// The cell on the screen.
    fn cell(&self, row: usize, column: usize) -> LayoutRect {
        self.rect(self.host.find(&format!("grid-cell-{row}-{column}")))
    }

    fn rect(&self, node: NodeId) -> LayoutRect {
        self.host.backend.scene().visual_rect_of(self.host.surface.store(), node).expect("a laid out cell")
    }

    /// How far a cell is from the edge at which lines begin.
    fn start_of(&self, rect: LayoutRect) -> f32 {
        match self.case.direction {
            InlineDirection::Ltr => rect.x,
            InlineDirection::Rtl => VIEW - rect.x - rect.width,
        }
    }

    /// The node on top at a point.
    fn touched(&self, start_of: f32, y: f32) -> Option<NodeId> {
        let x = if self.case.direction == InlineDirection::Rtl { VIEW - start_of } else { start_of };
        self.host.backend.scene().hit_test_painted(self.host.surface.store(), x, y)
    }

    /// A node and everything around it.
    fn around(&self, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let store = self.host.surface.store();
        std::iter::successors(Some(node), |&at| store.parent(at))
    }

    /// The row and the column of the cell that a node is in.
    fn cell_of(&self, node: NodeId) -> Option<(usize, usize)> {
        let store = self.host.surface.store();
        self.around(node).find_map(|at| {
            let id = store.try_row::<DebugId>(at)?;
            let (row, column) = id.test_id().strip_prefix("grid-cell-")?.split_once('-')?;
            Some((row.parse().ok()?, column.parse().ok()?))
        })
    }
}

fn near(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 0.1
}

#[test]
fn frozen_lines_stay_in_view_and_in_line_with_the_others() {
    for case in Case::all() {
        let mut grid = case.mount();
        let (width, height) = (case.width() - VIEW, case.height() - VIEW);
        for (x, y) in
            [(0.0, 0.0), (10.0, 10.0), (500.0, 0.0), (0.0, 900.0), (530.0, 910.0), (width, height), (0.0, height), (5.0, 5.0)]
        {
            grid.scroll(x, y);
            let (rows, columns) = grid
                .host
                .surface
                .in_root_scope(|| (grid.ctrl.visible_rows().get(), grid.ctrl.visible_cols().get()));
            // A cell in the middle, which is below no frozen one.
            let (row, column) = ((rows.start + rows.end) / 2, (columns.start + columns.end) / 2);
            let at = format!("{case:?} at {x}, {y}, cell {row}/{column}");
            let body = grid.cell(row, column);
            assert!(near(body.y, case.padding + row as f32 * ROW - y), "{at}: {body:?}");
            assert!(near(grid.start_of(body), case.padding + column as f32 * COLUMN - x), "{at}: {body:?}");
            for frozen in 0..case.rows {
                let title = grid.cell(frozen, column);
                assert!(near(title.x, body.x) && near(title.width, body.width), "{at}: {title:?} above {body:?}");
                assert!(near(title.y, (case.padding - y).max(0.0) + frozen as f32 * ROW), "{at}: {title:?}");
            }
            for frozen in 0..case.columns {
                let name = grid.cell(row, frozen);
                assert!(near(name.y, body.y) && near(name.height, body.height), "{at}: {name:?} beside {body:?}");
                let start = (case.padding - x).max(0.0) + frozen as f32 * COLUMN;
                assert!(near(grid.start_of(name), start), "{at}: {name:?}");
            }
        }
    }
}

#[test]
fn a_finger_on_a_frozen_cell_touches_the_scroller() {
    for case in Case::all().filter(|case| case.rows > 0 && case.columns > 0) {
        let mut grid = case.mount();
        grid.scroll(530.0, 910.0);
        let scroller = grid.host.find("grid");
        let (left, top) = (case.columns as f32 * COLUMN, case.rows as f32 * ROW);
        for (place, x, y, (row, column)) in [
            ("the corner", 5.0, 5.0, (Some(0), Some(0))),
            ("a title", left + 90.0, 5.0, (Some(0), None)),
            ("a name", 5.0, top + 90.0, (None, Some(0))),
            ("another cell", left + 90.0, top + 90.0, (None, None)),
        ] {
            let touched = grid.touched(x, y).unwrap_or_else(|| panic!("{case:?}: nothing at {place}"));
            assert!(grid.around(touched).any(|at| at == scroller), "{case:?}: a swipe on {place} does not scroll");
            let cell = grid.cell_of(touched).unwrap_or_else(|| panic!("{case:?}: no cell at {place}"));
            let is_right = row.map_or(cell.0 >= case.rows, |row| row == cell.0)
                && column.map_or(cell.1 >= case.columns, |column| column == cell.1);
            assert!(is_right, "{case:?}: {cell:?} is on top at {place}");
        }
    }
}

#[test]
fn a_scroll_that_needs_no_new_cells_changes_nothing() {
    for case in Case::all() {
        let mut grid = case.mount();
        grid.scroll(530.0, 910.0);
        grid.host.rest();
        for (x, y) in [(531.0, 910.0), (531.0, 911.0), (533.0, 913.0)] {
            grid.scroll(x, y);
            assert!(grid.host.surface.last_changes().is_empty(), "{case:?} at {x}, {y}");
        }
    }
}

#[test]
fn a_band_without_cells_takes_no_place() {
    let case = Case { direction: InlineDirection::Ltr, padding: 0.0, rows: 1, columns: 1 };
    let mut grid = case.mount();
    let shown = |grid: &Grid| {
        ["rows", "cols", "corner"].map(|band| {
            let (store, band) = (grid.host.surface.store(), grid.host.find(&format!("grid-frozen-{band}")));
            assert_eq!(store.row::<Layout>(band).position(), Position::Sticky);
            store.row::<Layout>(store.parent(band).expect("the box of a band")).display() != Display::None
        })
    };
    assert_eq!(shown(&grid), [true; 3]);
    for ((rows, columns), expected) in
        [((1, 0), [true, false, false]), ((0, 1), [false, true, false]), ((0, 0), [false; 3]), ((1, 1), [true; 3])]
    {
        grid.host.surface.in_root_scope(|| grid.ctrl.set_frozen(rows, columns));
        grid.host.commit();
        assert_eq!(shown(&grid), expected, "{rows} rows and {columns} columns");
    }
    // Only the first row and the first column are left.
    grid.host.surface.in_root_scope(|| grid.ctrl.set_dimensions(1, 1));
    grid.host.commit();
    assert_eq!(shown(&grid), [false, false, true]);
}

/// The wheel and the keys are the same: a host scrolls whatever scrolls around the node they are over.
#[test]
fn only_the_host_scrolls_when_a_wheel_turns_over_frozen_cells() {
    for direction in [InlineDirection::Ltr, InlineDirection::Rtl] {
        let grid = Case { direction, padding: 0.0, rows: 1, columns: 1 }.mount();
        let (scroller, store) = (grid.host.find("grid"), grid.host.surface.store());
        for cell in ["grid-cell-0-0", "grid-cell-0-2", "grid-cell-2-0"] {
            for at in grid.around(grid.host.find(cell)).take_while(|&at| at != scroller) {
                let listens = store.try_row::<Interaction>(at).is_some_and(|row| row.listeners().contains(InteractionEvent::Wheel));
                assert!(!listens, "{direction:?}: the app takes the wheel over {cell} away");
            }
        }
    }
}
