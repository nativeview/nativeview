//! Integration, dual-axis virtualization, frozen-column, TSV/CSV clipboard, accessibility, and
//! zero-allocation tests for [`DataGridState`], [`DataGridHandle`], and [`DataGrid`].

use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Mutex;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_accessibility::{TableSemantics, TableSortDirection};
use nativeview_backend_web::WebBackend;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

static GRID_ALLOC_LOCK: Mutex<()> = Mutex::new(());

fn count_live_role(store: &NodeStore, role: AriaRole) -> usize {
    store
        .node_rows()
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(idx, row)| {
            row.is_live()
                && store
                    .try_row::<Accessibility>(NodeId::new(*idx as u32, row.generation))
                    .and_then(|a| a.role())
                    == Some(role)
        })
        .count()
}

#[test]
fn data_grid_state_dual_axis_million_row_slicing_spacers_frozen_cols_and_navigation() {
    // 100,000 rows x 1,000 columns with 2 frozen leading columns and variable column widths.
    let cols: Vec<DataGridColumn> = (0..1_000)
        .map(|c| {
            DataGridColumn::new(format!("c{c}"), format!("Col {c}"))
                .width(if c % 3 == 0 { 150 } else { 100 })
        })
        .collect();
    let mut state = DataGridState::new(100_000, 32, cols, 640.0, 320.0)
        .with_frozen_cols(2)
        .with_overscan(2, 1);

    // Jump deep into the dataset: scroll_x = 40_000px, scroll_y = 1_600_000px.
    assert!(state.set_scroll(40_000.0, 1_600_000.0));
    let slice = state.visible_slice();
    assert_eq!(slice.frozen_cols, 2);
    assert!(slice.row_end - slice.row_start <= 18, "only O(viewport) rows rendered: {slice:?}");
    assert!(slice.col_end - slice.col_start <= 10, "only O(viewport) cols rendered: {slice:?}");
    assert!(slice.col_start >= 2, "scrollable cols must never overlap frozen cols");

    // Exact spacer sum invariants on BOTH axes!
    let vis_row_h: u64 = (slice.row_start..slice.row_end)
        .map(|r| u64::from(state.row_height(r)))
        .sum();
    assert_eq!(
        slice.top_spacer_px + vis_row_h + slice.bottom_spacer_px,
        slice.total_height_px
    );
    let vis_col_w: u64 = (slice.col_start..slice.col_end)
        .map(|c| u64::from(state.col_width(c)))
        .sum();
    assert_eq!(
        slice.frozen_width_px + slice.left_spacer_px + vis_col_w + slice.right_spacer_px,
        slice.total_width_px
    );

    // Resizing a column updates total_width_px in O(log C) and clamps to bounds.
    let before_total = state.visible_slice().total_width_px;
    assert!(state.resize_column(0, 220));
    assert_eq!(state.col_width(0), 220);
    assert_eq!(state.visible_slice().total_width_px, before_total + 70);
    assert!(state.resize_column(0, 5)); // clamps to MIN_DATA_GRID_COL_WIDTH = 40
    assert_eq!(state.col_width(0), MIN_DATA_GRID_COL_WIDTH);

    // Multi-cell rectangular range selection via keyboard + Shift + Cmd/Ctrl+A/C/V + Escape.
    assert_eq!(
        state.select_cell(CellCoord::new(10, 5), false),
        Some(CellRange::single(CellCoord::new(10, 5)))
    );
    let _ = state.handle_key("ArrowDown", true, false);
    let _ = state.handle_key("ArrowRight", true, false);
    let range = state.selection().expect("selection");
    assert_eq!(range.normalized(), (CellCoord::new(10, 5), CellCoord::new(11, 6)));
    assert_eq!(range.cell_count(), 4);
    assert!(range.contains(10, 5) && range.contains(11, 6) && !range.contains(12, 6));

    assert_eq!(
        state.handle_key("c", false, true),
        Some(DataGridAction::CopyRequested(range))
    );
    assert_eq!(
        state.handle_key("v", false, true),
        Some(DataGridAction::PasteRequested(CellCoord::new(11, 6)))
    );
    assert_eq!(
        state.handle_key("Enter", false, false),
        Some(DataGridAction::EditRequested(CellCoord::new(11, 6)))
    );
    let _ = state.handle_key("Escape", false, false);
    assert!(state.selection().unwrap().is_single_cell());

    // Selecting a frozen column never disturbs horizontal scroll_x.
    let sx_before = state.scroll_x();
    assert!(!state.scroll_cell_into_view(CellCoord::new(11, 0)));
    assert!((state.scroll_x() - sx_before).abs() < 1e-4);

    // Sort cycles None -> Ascending -> Descending -> None.
    assert_eq!(
        state.toggle_sort(1),
        Some(DataGridSort {
            col: 1,
            direction: TableSortDirection::Ascending
        })
    );
    assert_eq!(
        state.toggle_sort(1),
        Some(DataGridSort {
            col: 1,
            direction: TableSortDirection::Descending
        })
    );
    assert_eq!(state.toggle_sort(1), None);
}

#[test]
fn data_grid_clipboard_tsv_and_csv_roundtrip_handles_quotes_newlines_and_empty_cells() {
    let grid_data = [
        ["plain", "has\ttab", "has,comma"],
        ["multi\nline", "say \"hi\"", ""],
    ];
    let range = CellRange {
        anchor: CellCoord::new(1, 2),
        focus: CellCoord::new(0, 0),
    };
    let tsv = encode_range_tsv(range, |r, c| grid_data[r][c].to_owned());
    let parsed_tsv = parse_tsv_grid(&tsv);
    assert_eq!(
        parsed_tsv,
        vec![
            vec!["plain", "has\ttab", "has,comma"],
            vec!["multi\nline", "say \"hi\"", ""],
        ]
    );

    let csv = encode_range_csv(range, |r, c| grid_data[r][c].to_owned());
    let parsed_csv = parse_csv_grid(&csv);
    assert_eq!(parsed_csv, parsed_tsv);

    // Windows CRLF + trailing newline hygiene.
    let pasted = parse_tsv_grid("A\tB\r\nC\tD\r\n");
    assert_eq!(pasted, vec![vec!["A", "B"], vec!["C", "D"]]);
}

#[test]
fn data_grid_view_virtualizes_both_axes_emits_table_semantics_and_handles_keyboard() {
    let actions: Rc<RefCell<Vec<DataGridAction>>> = Rc::new(RefCell::new(Vec::new()));
    let actions_c = Rc::clone(&actions);
    let handle_slot: Rc<RefCell<Option<DataGridHandle>>> = Rc::new(RefCell::new(None));
    let handle_cap = Rc::clone(&handle_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let cols: Vec<DataGridColumn> = (0..200)
            .map(|c| DataGridColumn::new(format!("col-{c}"), format!("C{c}")).width(100))
            .collect();
        let state = DataGridState::new(10_000, 32, cols, 400.0, 200.0)
            .with_frozen_cols(1)
            .with_overscan(1, 1);
        let grid = use_data_grid(state);
        *handle_cap.borrow_mut() = Some(grid);
        let acts = Rc::clone(&actions_c);

        ThemeProvider::builder()
            .children(
                DataGrid::builder()
                    .grid(grid)
                    .test_id("sheet")
                    .render_cell(move |(r, c)| {
                        AnyView::new(Node::new().child(Text(format!("R{r}C{c}"))))
                    })
                    .on_action(move |a| acts.borrow_mut().push(a))
                    .build(),
            )
            .build()
    });
    let _ = surface.reconcile(FrameId(1));

    // 10,000 x 200 = 2,000,000 logical cells, yet mounted GridCells stay tiny O(viewport)!
    let mounted_cells = count_live_role(surface.store(), AriaRole::GridCell);
    assert!(
        mounted_cells > 0 && mounted_cells < 120,
        "expected O(viewport) mounted cells for 10k x 200 grid, got {mounted_cells}"
    );

    // Grid root emits TableSemantics row_count=10001 (header + 10k) and col_count=200.
    let grid_node = surface.store().find_by_test_id("sheet").expect("grid root");
    let sem = surface
        .store()
        .try_row::<TableSemantics>(grid_node)
        .expect("grid TableSemantics");
    assert_eq!(sem.row_count(), 10_001);
    assert_eq!(sem.col_count(), 200);

    // Click header 1 to sort ascending, verify TableSemantics::sort updates.
    let hdr1 = surface.store().find_by_test_id("sheet-hdr-1").expect("hdr 1");
    let mut press_hdr = EventBatchBuf::new();
    press_hdr.push_press(SurfaceId::new(1, 0), hdr1, TimestampUs(10), 0.0, 0.0);
    surface.dispatch_events(press_hdr.as_validated());
    let _ = surface.reconcile(FrameId(2));
    let hdr_sem = surface
        .store()
        .try_row::<TableSemantics>(hdr1)
        .expect("hdr TableSemantics");
    assert_eq!(hdr_sem.sort(), Some(TableSortDirection::Ascending));

    // Press ArrowRight + Shift on grid root -> selects (0, 0)..(0, 1).
    let mut key_ev = EventBatchBuf::new();
    key_ev.push_key(
        SurfaceId::new(1, 0),
        grid_node,
        TimestampUs(20),
        InteractionEvent::KeyDown,
        "ArrowRight",
        "ArrowRight",
        EventFlags::MOD_SHIFT,
        0,
    );
    surface.dispatch_events(key_ev.as_validated());
    let _ = surface.reconcile(FrameId(3));

    let grid = handle_slot.borrow().expect("grid handle");
    let sel = surface.runtime().run(|| grid.selection()).expect("selection");
    assert_eq!(sel.normalized(), (CellCoord::new(0, 0), CellCoord::new(0, 1)));

    // Web SSR emits grid, row, columnheader, and gridcell roles cleanly.
    let ssr = WebBackend::new().render_html(surface.store());
    assert!(ssr.contains("role=\"grid\""), "missing grid role in SSR");
    assert!(ssr.contains("role=\"columnheader\""), "missing columnheader role in SSR");
    assert!(ssr.contains("role=\"gridcell\""), "missing gridcell role in SSR");
}

#[test]
fn data_grid_steady_state_slicing_navigation_and_resizing_are_zero_allocation() {
    let _guard = GRID_ALLOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let (_, probe) = count_allocs(|| {
        let boxed = black_box(Box::new(99_u64));
        black_box(*boxed)
    });
    assert!(probe >= 1, "positive control must record >= 1 alloc");

    let cols: Vec<DataGridColumn> = (0..500)
        .map(|c| DataGridColumn::new(format!("c{c}"), format!("C{c}")).width(100))
        .collect();
    let mut state = DataGridState::new(50_000, 32, cols, 800.0, 600.0).with_frozen_cols(2);
    let _ = state.select_cell(CellCoord::new(0, 0), false);

    let (_, allocs) = count_allocs(|| {
        for i in 0..1_000_u32 {
            let sx = ((i * 53) % 20_000) as f64;
            let sy = ((i * 97) % 100_000) as f64;
            let _ = black_box(state.set_scroll(sx, sy));
            let _ = black_box(state.visible_slice());
            let _ = black_box(state.handle_key("ArrowDown", i % 3 == 0, false));
            let _ = black_box(state.handle_key("ArrowRight", false, false));
            let _ = black_box(state.resize_column((i % 10) as usize, 90 + (i % 60)));
            let _ = black_box(state.resize_row((i % 50) as usize, 28 + (i % 16)));
        }
    });

    assert_eq!(
        allocs, 0,
        "steady-state DataGridState slicing/navigation/resize allocated {allocs} times"
    );
}
