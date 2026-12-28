//! Regression tests for `DataGrid` double-click column width reset (via ABI `click_count`) and
//! mandatory OWASP formula neutralization in `export_range_csv_safe`.

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_tables::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

#[test]
fn data_grid_double_click_reset_via_click_count_and_mandatory_safe_csv_export() {
    let mut reset_state = DataGridState::new(
        2,
        32,
        vec![DataGridColumn::new("a", "A").width(140)],
        400.0,
        200.0,
    );
    assert!(reset_state.resize_column(0, 220));
    assert_eq!(reset_state.col_width(0), 220);
    assert!(reset_state.reset_column_width(0));
    assert_eq!(reset_state.col_width(0), 140);

    // Live UI double-click via ABI `push_press_with_detail(..., 2)` resets resized column!
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let grid = use_data_grid(DataGridState::new(
            4,
            32,
            vec![DataGridColumn::new("a", "A").width(140)],
            400.0,
            200.0,
        ));
        let _ = grid.resize_column(0, 230);
        ThemeProvider::builder()
            .children(
                DataGrid::builder()
                    .grid(grid)
                    .test_id("dbl-grid")
                    .render_cell(|(r, c)| AnyView::new(Node::new().child(Text(format!("{r}:{c}")))))
                    .build(),
            )
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let sep = surface
        .store()
        .find_by_test_id("dbl-grid-resize-0")
        .expect("resize handle");
    let mut dbl = EventBatchBuf::new();
    dbl.push_press_with_detail(SurfaceId::ROOT, sep, TimestampUs(10_000), 10.0, 10.0, 2);
    surface.dispatch_events(dbl.as_validated());
    let _ = surface.reconcile(FrameId(2));
    let html = nativeview_backend_web::WebBackend::new().render_html(surface.store());
    assert!(
        html.contains("aria-valuenow=\"140\""),
        "ABI click_count=2 double-click must reset column width back to 140px"
    );

    // `export_range_csv_safe` ALWAYS enforces OWASP formula neutralization even if `FormulaGuard::None` is passed!
    let forced_unsafe_opts = CsvExportOptions::excel_for_locale("de-DE")
        .with_formula_guard(FormulaGuard::None);
    let safe_csv = export_range_csv_safe(
        &["Formula"],
        CellRange::single(CellCoord::new(0, 0)),
        |_, _| "=SUM(A1:A2)".to_owned(),
        &forced_unsafe_opts,
    );
    assert!(safe_csv.starts_with('\u{FEFF}'));
    assert!(
        safe_csv.contains("'=SUM(A1:A2)"),
        "export_range_csv_safe must never allow FormulaGuard::None to bypass neutralization"
    );
}
