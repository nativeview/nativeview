//! Integration, dual-axis virtualization, frozen-column, TSV/CSV clipboard, accessibility,
//! pointer/keyboard resize, and zero-allocation tests for [`DataGridState`], [`DataGridHandle`],
//! and [`DataGrid`].

use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Mutex;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_accessibility::{TableSemantics, TableSortDirection};
use nativeview_backend_web::WebBackend;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, Scroll};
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

fn send_key(surface: &mut ReactiveSurface, target: NodeId, ts: u64, key: &str, flags: EventFlags) {
    let mut batch = EventBatchBuf::new();
    batch.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: target, timestamp: TimestampUs(ts), key, code: key, flags, key_code: 0 });
    surface.dispatch_events(batch.as_validated());
}

#[test]
fn data_grid_state_dual_axis_slicing_bounds_navigation_and_oversized_scroll_stability() {
    // P0 #9: Builder order independence + normalization of degenerate min/max/width.
    let col_a = DataGridColumn::new("a", "A").width(20).width_bounds(10, 500);
    let col_b = DataGridColumn::new("b", "B").width_bounds(10, 500).width(20);
    let col_degenerate = DataGridColumn {
        id: "deg".into(),
        title: "Deg".into(),
        width_px: 0,
        min_width_px: 0,
        max_width_px: 0,
        sortable: false,
        resizable: true,
    };
    let mut norm_state = DataGridState::new(10, 32, vec![col_a, col_b, col_degenerate], 400.0, 200.0);
    assert_eq!(norm_state.col_width(0), 20);
    assert_eq!(norm_state.col_width(1), 20);
    assert_eq!(norm_state.col_width(2), 1);
    assert!(!norm_state.resize_column(2, 50)); // min==max==1, no panic!
    assert_eq!(norm_state.toggle_sort(2), None); // non-sortable no-op

    // P2 #3: Exact boundary overscan with overscan = (0, 0) (320px / 32px = exact 10 rows).
    let exact_cols: Vec<DataGridColumn> = (0..10)
        .map(|c| DataGridColumn::new(format!("c{c}"), format!("C{c}")).width(100))
        .collect();
    let exact = DataGridState::new(100, 32, exact_cols, 400.0, 320.0).with_overscan(0, 0);
    let exact_slice = exact.visible_slice();
    assert_eq!((exact_slice.row_start, exact_slice.row_end), (0, 10));
    assert_eq!((exact_slice.col_start, exact_slice.col_end), (0, 4));

    // P0 #11: max_x aligns with total_width - viewport_width even when viewport < frozen_width.
    let narrow_cols: Vec<DataGridColumn> = (0..5)
        .map(|c| DataGridColumn::new(format!("c{c}"), format!("C{c}")).width(100))
        .collect();
    let mut narrow = DataGridState::new(20, 32, narrow_cols, 150.0, 200.0).with_frozen_cols(2);
    assert!(narrow.set_scroll(10_000.0, 0.0));
    assert!((narrow.scroll_x() - 350.0).abs() < 1e-4, "expected 500 - 150 = 350, got {}", narrow.scroll_x());

    // P1 #6: Oversized cell scroll_cell_into_view stabilizes without oscillating!
    let mut big = DataGridState::new(
        5,
        32,
        vec![
            DataGridColumn::new("c0", "C0").width(500).width_bounds(40, 1000),
            DataGridColumn::new("c1", "C1").width(500).width_bounds(40, 1000),
        ],
        200.0,
        100.0,
    )
    .with_row_heights(vec![50, 400, 50, 50, 50]);
    assert!(big.scroll_cell_into_view(CellCoord::new(1, 1)));
    assert!((big.scroll_y() - 50.0).abs() < 1e-4, "oversized row pins to row_top");
    assert!((big.scroll_x() - 500.0).abs() < 1e-4, "oversized col pins to col_left");
    assert!(
        !big.scroll_cell_into_view(CellCoord::new(1, 1)),
        "second scroll_cell_into_view on oversized cell must NOT oscillate"
    );

    // P0 #8: PageDown extreme-viewport non-panic + Tab/Shift+Tab returning None!
    let mut extreme = DataGridState::new(
        50,
        32,
        vec![DataGridColumn::new("c0", "C0"), DataGridColumn::new("c1", "C1")],
        800.0,
        f64::MAX,
    );
    let _ = extreme.select_cell(CellCoord::new(10, 0), false);
    assert_eq!(
        extreme.handle_key("PageDown", false, false),
        Some(DataGridAction::Selected(CellRange::single(CellCoord::new(49, 0))))
    );
    assert_eq!(extreme.handle_key("Tab", false, false), None);
    assert_eq!(extreme.handle_key("Tab", true, false), None);

    // 100,000 rows x 1,000 columns with 2 frozen leading columns and exact spacer invariants.
    let cols: Vec<DataGridColumn> = (0..1_000)
        .map(|c| {
            DataGridColumn::new(format!("c{c}"), format!("Col {c}"))
                .width(if c % 3 == 0 { 150 } else { 100 })
        })
        .collect();
    let mut state = DataGridState::new(100_000, 32, cols, 640.0, 320.0)
        .with_frozen_cols(2)
        .with_overscan(2, 1);
    assert!(state.set_scroll(40_000.0, 1_600_000.0));
    let slice = state.visible_slice();
    assert_eq!(slice.frozen_cols, 2);
    assert!(slice.row_end - slice.row_start <= 18);
    assert!(slice.col_end - slice.col_start <= 10);
    let vis_row_h: u64 = (slice.row_start..slice.row_end)
        .map(|r| u64::from(state.row_height(r)))
        .sum();
    assert_eq!(slice.top_spacer_px + vis_row_h + slice.bottom_spacer_px, slice.total_height_px);
    let vis_col_w: u64 = (slice.col_start..slice.col_end)
        .map(|c| u64::from(state.col_width(c)))
        .sum();
    assert_eq!(
        slice.frozen_width_px + slice.left_spacer_px + vis_col_w + slice.right_spacer_px,
        slice.total_width_px
    );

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
fn data_grid_clipboard_roundtrip_single_col_empty_tails_and_delimiter_guards() {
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
    assert_eq!(parse_csv_grid(&encode_range_csv(range, |r, c| grid_data[r][c].to_owned())), parsed_tsv);

    // P0 #10: 1-column empty-tail roundtrips [["A"], [""]], [[""], [""]], [[""]].
    let one_col_a = [["A"], [""]];
    let r2 = CellRange {
        anchor: CellCoord::new(0, 0),
        focus: CellCoord::new(1, 0),
    };
    assert_eq!(
        parse_tsv_grid(&encode_range_tsv(r2, |r, c| one_col_a[r][c].to_owned())),
        vec![vec!["A"], vec![""]]
    );
    assert_eq!(
        parse_csv_grid(&encode_range_csv(r2, |r, c| one_col_a[r][c].to_owned())),
        vec![vec!["A"], vec![""]]
    );
    assert_eq!(
        parse_tsv_grid(&encode_range_tsv(r2, |_, _| String::new())),
        vec![vec![""], vec![""]]
    );
    assert_eq!(
        parse_tsv_grid(&encode_range_tsv(CellRange::single(CellCoord::new(0, 0)), |_, _| String::new())),
        vec![vec![""]]
    );

    // P0 #10: Non-ASCII & invalid delimiters safely return empty without panicking on UTF-8.
    assert!(parse_delimited_grid("héllo,world", 0x80).is_empty());
    assert!(parse_delimited_grid("a,b", b'"').is_empty());
    assert!(parse_delimited_grid("a,b", b'\n').is_empty());
    assert!(parse_delimited_grid("a,b", b'\r').is_empty());

    // Extreme CellRange saturating row_count/col_count never overflows.
    let extreme_range = CellRange {
        anchor: CellCoord::new(0, 0),
        focus: CellCoord::new(usize::MAX, usize::MAX),
    };
    assert_eq!(extreme_range.row_count(), usize::MAX);
    assert_eq!(extreme_range.col_count(), usize::MAX);
}

#[test]
fn data_grid_view_virtualization_aria_scroll_resize_and_sort_isolation() {
    let actions: Rc<RefCell<Vec<DataGridAction>>> = Rc::new(RefCell::new(Vec::new()));
    let actions_c = Rc::clone(&actions);
    let handle_slot: Rc<RefCell<Option<DataGridHandle>>> = Rc::new(RefCell::new(None));
    let handle_cap = Rc::clone(&handle_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let cols: Vec<DataGridColumn> = (0..200)
            .map(|c| {
                DataGridColumn::new(format!("col-{c}"), format!("C{c}"))
                    .width(100)
                    .sortable(c != 0)
            })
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

    let grid = handle_slot.borrow().expect("grid handle");
    let mounted_cells = count_live_role(surface.store(), AriaRole::GridCell);
    assert!(mounted_cells > 0 && mounted_cells < 120, "got {mounted_cells}");

    // P1 #7: Clicking non-sortable col 0 is a no-op (no sort_rev bump, no Sorted action).
    let sort_rev_0 = surface.runtime().run(|| grid.sort_rev_signal().peek());
    let hdr0 = surface.store().find_by_test_id("sheet-hdr-0").expect("hdr 0");
    let mut press0 = EventBatchBuf::new();
    press0.push_press(SurfaceId::new(1, 0), hdr0, TimestampUs(5), 0.0, 0.0);
    surface.dispatch_events(press0.as_validated());
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(surface.runtime().run(|| grid.sort_rev_signal().peek()), sort_rev_0);
    assert_eq!(surface.runtime().run(|| grid.sort()), None);

    // P1 #5 & P2 #3: Keyboard Enter on sortable col 1 sorts WITHOUT bumping layout_rev!
    let layout_rev_before = surface.runtime().run(|| grid.layout_rev_signal().peek());
    let hdr1 = surface.store().find_by_test_id("sheet-hdr-1").expect("hdr 1");
    send_key(&mut surface, hdr1, 10, "Enter", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(
        surface
            .store()
            .try_row::<TableSemantics>(hdr1)
            .and_then(|s| s.sort()),
        Some(TableSortDirection::Ascending)
    );
    assert_eq!(
        surface.runtime().run(|| grid.layout_rev_signal().peek()),
        layout_rev_before,
        "sorting must NOT bump layout_rev"
    );

    // P1 #7 & P1 #5: on_pan resize updates width, suppresses sort, ignores NaN, and supports keyboard resize.
    let resize1 = surface.store().find_by_test_id("sheet-resize-1").expect("resize 1");
    let sort_before_pan = surface.runtime().run(|| grid.sort());
    let mut pan_ev = EventBatchBuf::new();
    pan_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), resize1, TimestampUs(15), InteractionEvent::PointerDown, 100.0, 10.0) });
    pan_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), resize1, TimestampUs(16), InteractionEvent::PointerMove, 145.0, 10.0) });
    pan_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), resize1, TimestampUs(17), InteractionEvent::PointerMove, f32::NAN, 10.0) });
    pan_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 0, pointer_type: 0, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), resize1, TimestampUs(18), InteractionEvent::PointerUp, 145.0, 10.0) });
    pan_ev.push_press(SurfaceId::new(1, 0), resize1, TimestampUs(19), 0.0, 0.0);
    surface.dispatch_events(pan_ev.as_validated());
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(surface.runtime().run(|| grid.col_width(1)), 145);
    assert_eq!(surface.runtime().run(|| grid.sort()), sort_before_pan, "resize handle press must suppress sort");

    send_key(&mut surface, resize1, 20, "ArrowRight", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(5));
    assert_eq!(surface.runtime().run(|| grid.col_width(1)), 155);
    let ssr_resized = WebBackend::new().render_html(surface.store());
    assert!(ssr_resized.contains("aria-valuenow=\"155\""), "separator aria-valuenow");
    assert!(ssr_resized.contains("aria-valuemin=\"40\""), "separator aria-valuemin");
    assert!(ssr_resized.contains("aria-valuemax=\"1600\""), "separator aria-valuemax");

    // Live on_scroll virtualization updates visible rows & mounted cells cleanly.
    let body = surface.store().find_by_test_id("sheet-body").expect("grid body");
    let mut scroll_ev = EventBatchBuf::new();
    scroll_ev.push_scroll(nativeview_abi::ScrollEventInput { surface: SurfaceId::new(1, 0), node: body, timestamp: TimestampUs(25), x: 500.0, y: 3_200.0, content_width: 20_000.0, content_height: 320_000.0 });
    surface.dispatch_events(scroll_ev.as_validated());
    let _ = surface.reconcile(FrameId(6));
    let scrolled_slice = surface.runtime().run(|| grid.visible_slice());
    assert!(scrolled_slice.row_start >= 95 && scrolled_slice.row_start <= 105, "{scrolled_slice:?}");
    assert!(surface.store().find_by_test_id("sheet-cell-100-0").is_some(), "frozen col cell at row 100");
    assert!(surface.store().find_by_test_id("sheet-cell-100-5").is_some(), "scrolled body cell at row 100");

    // P0 #11: Shrinking viewport / resizing column clamps scroll and bumps scroll_seq!
    let seq_before = surface.runtime().run(|| grid.scroll_seq_signal().peek());
    surface.runtime().run(|| {
        let _ = grid.set_scroll(100_000.0, 1_000_000.0);
        let _ = grid.set_viewport(1_200.0, 800.0);
    });
    let _ = surface.reconcile(FrameId(7));
    assert!(surface.runtime().run(|| grid.scroll_seq_signal().peek()) > seq_before);
    assert!(surface.store().try_row::<Scroll>(body).is_some());

    // P1 #5: Selection updates aria-activedescendant + aria-multiselectable="true" in Web SSR!
    let grid_node = surface.store().find_by_test_id("sheet").expect("grid root");
    surface.runtime().run(|| {
        let _ = grid.select_cell(CellCoord::new(100, 5), false);
    });
    let _ = surface.reconcile(FrameId(8));
    let ssr = WebBackend::new().render_html(surface.store());
    assert!(ssr.contains("role=\"grid\""), "grid role");
    assert!(ssr.contains("aria-multiselectable=\"true\""), "multiselectable");
    assert!(
        ssr.contains("aria-activedescendant=\"sheet-cell-100-5\""),
        "expected aria-activedescendant in SSR"
    );
    assert!(ssr.contains("role=\"presentation\""), "presentation wrappers");

    // Tab on grid root does NOT mutate selection (returns None so focus exits widget).
    let sel_before_tab = surface.runtime().run(|| grid.selection());
    send_key(&mut surface, grid_node, 30, "Tab", EventFlags::EMPTY);
    let _ = surface.reconcile(FrameId(9));
    assert_eq!(surface.runtime().run(|| grid.selection()), sel_before_tab);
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
    let mut state = DataGridState::new(50_000, 32, cols, 800.0, 600.0)
        .with_frozen_rows(2)
        .with_frozen_cols(2)
        .with_auto_measure_rows(true);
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
            let _ = black_box(state.record_measured_row_height((i % 50) as usize, 36.0 + (i % 24) as f32));
        }
    });

    assert_eq!(
        allocs, 0,
        "steady-state DataGridState slicing/navigation/resize/auto-measure allocated {allocs} times"
    );
}

#[test]
fn data_grid_frozen_rows_and_auto_measured_variable_row_heights() {
    // 1. State-level frozen rows conservation & scroll_cell_into_view clearing frozen rows.
    let cols: Vec<DataGridColumn> = (0..20)
        .map(|c| DataGridColumn::new(format!("c{c}"), format!("Col {c}")).width(100))
        .collect();
    let mut state = DataGridState::new(1_000, 32, cols, 500.0, 260.0)
        .with_frozen_rows(2)
        .with_frozen_cols(1)
        .with_auto_measure_rows(true)
        .with_overscan(1, 1);
    assert_eq!(state.frozen_rows(), 2);
    assert_eq!(state.frozen_rows_height_px(), 64);
    assert!(state.auto_measure_rows());

    assert!(state.record_measured_row_height(0, 44.0));
    assert_eq!(state.row_height(0), 44);
    assert_eq!(state.frozen_rows_height_px(), 76);
    assert!(!state.record_measured_row_height(0, 44.2), "within hysteresis");

    assert!(state.set_scroll(300.0, 3_200.0));
    let sl = state.visible_slice();
    assert_eq!(sl.frozen_rows, 2);
    assert_eq!(sl.frozen_rows_height_px, 76);
    assert!(sl.row_start >= 2);
    let vis_row_h: u64 = (sl.row_start..sl.row_end)
        .map(|r| u64::from(state.row_height(r)))
        .sum();
    assert_eq!(
        sl.frozen_rows_height_px + sl.top_spacer_px + vis_row_h + sl.bottom_spacer_px,
        sl.total_height_px
    );

    // 2. Live HeadlessBackend layout: header row stays fixed while tall body row auto-measures,
    //    and frozen data row 0 remains mounted even when scrolled deep vertically.
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_style::TypedStyle;

    let handle_slot: Rc<RefCell<Option<DataGridHandle>>> = Rc::new(RefCell::new(None));
    let handle_cap = Rc::clone(&handle_slot);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 480.0, height: 280.0, scale_factor: 1.0 });
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cols: Vec<DataGridColumn> = (0..12)
            .map(|c| DataGridColumn::new(format!("c{c}"), format!("H{c}")).width(100))
            .collect();
        let st = DataGridState::new(500, 32, cols, 480.0, 240.0)
            .with_frozen_rows(1)
            .with_frozen_cols(1)
            .with_auto_measure_rows(true)
            .with_overscan(1, 1);
        let grid = use_data_grid(st);
        *handle_cap.borrow_mut() = Some(grid);
        ThemeProvider::builder()
            .children(
                Node::new()
                    .style(TypedStyle::new().width_px(480.0).height_px(280.0))
                    .child(
                        DataGrid::builder()
                            .grid(grid)
                            .header_height(40)
                            .test_id("auto-sheet")
                            .render_cell(|(r, c)| {
                                let h = if r == 2 && c == 1 { 72.0 } else { 20.0 };
                                AnyView::new(
                                    Node::new()
                                        .style(TypedStyle::new().height_px(h))
                                        .child(Text(format!("R{r}C{c}"))),
                                )
                            })
                            .build(),
                    ),
            )
            .build()
    });
    let mut frame = FrameId::ZERO;
    let mut ts = 16_000u64;
    let mut layout_buf = EventBatchBuf::new();
    for _ in 0..6 {
        frame = frame.next();
        surface.commit_to(frame, &mut backend).expect("commit");
        ts += 16_000;
        layout_buf.clear();
        let pushed = backend.scene_mut().push_changed_layout_events(
            surface.store(),
            surface.last_changes(),
            SurfaceId::ROOT,
            TimestampUs(ts),
            &mut layout_buf,
        );
        if pushed == 0 {
            break;
        }
        let _ = surface.dispatch_events(layout_buf.as_validated());
    }
    let grid = handle_slot.borrow().expect("handle");
    let measured_r2 = surface.runtime().run(|| grid.row_height(2));
    assert!(measured_r2 >= 72, "row 2 must auto-measure >= 72px, got {measured_r2}");

    // Scroll deep vertically & horizontally: frozen summary row 0 and frozen col 0 stay mounted!
    let body = surface.store().find_by_test_id("auto-sheet-body").expect("body");
    let mut sev = EventBatchBuf::new();
    sev.push_scroll(nativeview_abi::ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: body,
        timestamp: TimestampUs(ts + 16_000),
        x: 400.0,
        y: 3_200.0,
        content_width: 1_200.0,
        content_height: 16_000.0,
    });
    let _ = surface.dispatch_events(sev.as_validated());
    frame = frame.next();
    surface.commit_to(frame, &mut backend).expect("commit scrolled");
    assert!(surface.store().find_by_test_id("auto-sheet-hdr-0").is_some(), "frozen corner header");
    assert!(surface.store().find_by_test_id("auto-sheet-cell-0-0").is_some(), "frozen summary corner");
    assert!(surface.store().find_by_test_id("auto-sheet-cell-0-5").is_some(), "frozen summary row scrolled col");
    assert!(surface.store().find_by_test_id("auto-sheet-cell-100-0").is_some(), "frozen col at scrolled row 100");
    assert!(surface.store().find_by_test_id("auto-sheet-cell-100-5").is_some(), "scrolled body cell (100, 5)");
}

#[test]
fn data_grid_batched_row_resize_dynamic_header_fractional_measure_and_fixed_clip() {
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_reactive::{batch, Signal};
    use nativeview_style::TypedStyle;

    fn pump(surface: &mut ReactiveSurface, backend: &mut HeadlessBackend, frame: &mut FrameId, ts: &mut u64) {
        let mut layout_buf = EventBatchBuf::new();
        for _ in 0..6 {
            *frame = frame.next();
            surface.commit_to(*frame, backend).expect("commit");
            *ts += 16_000;
            layout_buf.clear();
            let pushed = backend.scene_mut().push_changed_layout_events(
                surface.store(), surface.last_changes(), SurfaceId::ROOT, TimestampUs(*ts), &mut layout_buf,
            );
            if pushed == 0 { break; }
            let _ = surface.dispatch_events(layout_buf.as_validated());
        }
    }
    let rect_of = |s: &ReactiveSurface, b: &HeadlessBackend, tid: &str| {
        let id = s.store().find_by_test_id(tid).unwrap_or_else(|| panic!("missing {tid}"));
        b.scene().visual_rect_of(s.store(), id).expect("rect")
    };

    // 1. Fractional auto-measure parity, dynamic header_height sync, and batched multi-row resize.
    let handle_slot: Rc<RefCell<Option<DataGridHandle>>> = Rc::new(RefCell::new(None));
    let handle_cap = Rc::clone(&handle_slot);
    let hdr_sig_slot: Rc<RefCell<Option<Signal<u32>>>> = Rc::new(RefCell::new(None));
    let hdr_sig_cap = Rc::clone(&hdr_sig_slot);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 480.0, height: 280.0, scale_factor: 1.0 });
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cols: Vec<DataGridColumn> = (0..6)
            .map(|c| DataGridColumn::new(format!("c{c}"), format!("H{c}")).width(100))
            .collect();
        let st = DataGridState::new(40, 32, cols, 480.0, 240.0)
            .with_frozen_rows(1).with_frozen_cols(1).with_auto_measure_rows(true).with_overscan(1, 1);
        let grid = use_data_grid(st);
        let hdr_h = Signal::new(36u32);
        *handle_cap.borrow_mut() = Some(grid);
        *hdr_sig_cap.borrow_mut() = Some(hdr_h);
        ThemeProvider::builder().children(
            Node::new().style(TypedStyle::new().width_px(480.0).height_px(280.0)).child(
                DataGrid::builder()
                    .grid(grid)
                    .header_height(move || hdr_h.get())
                    .test_id("parity-grid")
                    .render_cell(|(r, c)| {
                        let h = if c == 1 { match r { 1 => 47.25, 2 => 33.3, 3 => 39.75, _ => 18.0 } } else { 18.0 };
                        AnyView::new(Node::new().style(TypedStyle::new().height_px(h)))
                    })
                    .build(),
            ),
        ).build()
    });
    let (mut frame, mut ts) = (FrameId::ZERO, 16_000u64);
    pump(&mut surface, &mut backend, &mut frame, &mut ts);

    let grid = handle_slot.borrow().expect("grid");
    let hdr_sig = hdr_sig_slot.borrow().expect("hdr_sig");
    let expected_y4 = surface.runtime().run(|| 36.0 + (0..4).map(|r| grid.row_height(r) as f32).sum::<f32>());
    let r4_rel_y = rect_of(&surface, &backend, "parity-grid-cell-4-1").y - rect_of(&surface, &backend, "parity-grid-hdr-0").y;
    assert!(
        (r4_rel_y - expected_y4).abs() <= 0.5,
        "fractional auto-measured rows must not drift between DataGridState ({expected_y4}) and VirtualGrid2D ({r4_rel_y})"
    );

    // Dynamic header_height (36 -> 56) updates DataGridState body viewport height & max_scroll_y.
    surface.runtime().run(|| hdr_sig.set(56));
    pump(&mut surface, &mut backend, &mut frame, &mut ts);
    assert!((rect_of(&surface, &backend, "parity-grid-hdr-0").height - 56.0).abs() <= 0.5);
    let expected_max_56 = surface.runtime().run(|| {
        let _ = grid.set_scroll(0.0, 999_999.0);
        grid.visible_slice().total_height_px as f64 - (278.0 - 56.0)
    });
    pump(&mut surface, &mut backend, &mut frame, &mut ts);
    let body_id = surface.store().find_by_test_id("parity-grid-body").expect("body");
    let req_y = surface.store().try_row::<Scroll>(body_id).and_then(|s| s.requested_scroll_y()).unwrap_or(0.0);
    assert!(
        (f64::from(req_y) - expected_max_56).abs() <= 2.0,
        "dynamic header_height=56 must sync DataGridState viewport height (req_y={req_y}, expected~{expected_max_56})"
    );

    // Batched multi-row resize applies EVERY resized row to VirtualGrid2D.
    surface.runtime().run(|| {
        let _ = grid.set_scroll(0.0, 0.0);
        batch(|| {
            assert!(grid.resize_row(1, 84));
            assert!(grid.resize_row(2, 96));
        });
    });
    pump(&mut surface, &mut backend, &mut frame, &mut ts);
    assert!((rect_of(&surface, &backend, "parity-grid-cell-1-1").height - 84.0).abs() <= 0.5);
    assert!((rect_of(&surface, &backend, "parity-grid-cell-2-1").height - 96.0).abs() <= 0.5);

    // 2. Fixed-height grid (auto_measure_rows = false): tall 96px child clips strictly to 32px.
    let mut fixed_backend = HeadlessBackend::new();
    fixed_backend.set_viewport(SurfaceId::ROOT, Viewport { width: 320.0, height: 200.0, scale_factor: 1.0 });
    let mut fixed_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cols = vec![DataGridColumn::new("c0", "C0").width(120), DataGridColumn::new("c1", "C1").width(120)];
        let grid = use_data_grid(DataGridState::new(10, 32, cols, 320.0, 160.0));
        ThemeProvider::builder().children(
            Node::new().style(TypedStyle::new().width_px(320.0).height_px(200.0)).child(
                DataGrid::builder()
                    .grid(grid)
                    .test_id("fixed-grid")
                    .render_cell(|(r, _)| AnyView::new(Node::new().style(TypedStyle::new().height_px(if r == 0 { 96.0 } else { 20.0 }))))
                    .build(),
            ),
        ).build()
    });
    let (mut f2, mut t2) = (FrameId::ZERO, 16_000u64);
    pump(&mut fixed_surface, &mut fixed_backend, &mut f2, &mut t2);
    let c0_rect = rect_of(&fixed_surface, &fixed_backend, "fixed-grid-cell-0-0");
    let c1_rect = rect_of(&fixed_surface, &fixed_backend, "fixed-grid-cell-1-0");
    assert!((c0_rect.height - 32.0).abs() <= 0.5, "fixed row 0 must clip to 32px, got {}", c0_rect.height);
    assert!(c1_rect.y >= c0_rect.y + c0_rect.height - 0.5, "row 0 must not bleed over row 1");

    let empty = DataGridState::new(0, 32, vec![DataGridColumn::new("a", "A")], 400.0, 200.0).with_frozen_rows(5);
    assert_eq!((empty.frozen_rows(), empty.visible_slice().total_height_px), (0, 0));
    let all_frozen = DataGridState::new(2, 32, vec![DataGridColumn::new("a", "A")], 400.0, 200.0).with_frozen_rows(5);
    let sl = all_frozen.visible_slice();
    assert_eq!((sl.frozen_rows, sl.row_start, sl.row_end, sl.frozen_rows_height_px), (2, 2, 2, 64));
}
