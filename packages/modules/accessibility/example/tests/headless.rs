//! Headless reactive Accessibility & AccessKit bridge verification for
//! `packages/modules/accessibility/example`.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_accessibility::{AriaSortDirection, SetSemantics, TableSemantics};
use nativeview_accessibility_showcase::app::AccessibilityShowcaseApp;
use nativeview_accessibility_showcase::state::run_live_accesskit_audit;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_tables::tables::{Accessibility, AriaLive, AriaRole, AriaTriState, TextContent};
use nativeview_tables::TestIdExt;

fn a11y_text(app: &ReactiveRuntimeApp, test_id: &str) -> String {
    let id = app
        .surface()
        .store()
        .get_by_test_id(test_id)
        .expect("node with test_id must exist");
    app.surface()
        .store()
        .try_row::<TextContent>(id)
        .map(|r| r.text().to_owned())
        .unwrap_or_default()
}

#[test]
fn interactive_sort_disclosure_live_priority_and_accesskit_audit_work_end_to_end() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, AccessibilityShowcaseApp::new);
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    let mut flush = |app: &mut ReactiveRuntimeApp| {
        app.surface_mut()
            .commit_to(FrameId(frame), &mut headless)
            .expect("commit frame");
        frame += 1;
    };
    flush(&mut app);

    assert!(a11y_text(&app, "a11y-status-line").contains("Sort: ascending"));
    assert!(a11y_text(&app, "a11y-table-summary").contains("Top row: Android ICU (2 ms)"));
    let col_id = app
        .surface()
        .store()
        .get_by_test_id("a11y-col-latency")
        .expect("a11y-col-latency");
    assert_eq!(
        app.surface()
            .store()
            .try_row::<TableSemantics>(col_id)
            .and_then(|r| r.sort()),
        Some(AriaSortDirection::Ascending)
    );
    let rank_id = app
        .surface()
        .store()
        .get_by_test_id("a11y-active-rank")
        .expect("a11y-active-rank");
    assert_eq!(
        app.surface()
            .store()
            .try_row::<SetSemantics>(rank_id)
            .map(|r| (r.pos_in_set(), r.set_size())),
        Some((1, 3))
    );

    // Verify valid WAI-ARIA 1.2 owned-child hierarchy:
    // - `a11y-table` owns exactly 4 `role="row"` children (1 header + 3 data rows with `role="cell"`).
    // - `a11y-table-summary`, `a11y-active-rank`, and `a11y-disclosure-body` are outside `a11y-table`.
    // - `a11y-active-rank` (`role="listitem"`) is owned by `a11y-rank-list` (`role="list"`).
    // - `a11y-disclosure-body` (`role="region"`) has a non-empty accessible label.
    let store = app.surface().store();
    let table_id = store.get_by_test_id("a11y-table").expect("a11y-table");
    let table_children = store.children(table_id);
    assert_eq!(table_children.len(), 4, "table must own header + 3 data rows");
    for (idx, &row_id) in table_children.iter().enumerate() {
        assert_eq!(
            store.try_row::<Accessibility>(row_id).and_then(|r| r.role()),
            Some(AriaRole::Row),
            "table child #{idx} must have role=row"
        );
        let cells = store.children(row_id);
        assert_eq!(cells.len(), 3, "row #{idx} must have 3 cells/headers");
        let expected_cell_role = if idx == 0 {
            AriaRole::ColumnHeader
        } else {
            AriaRole::Cell
        };
        for &cell_id in cells {
            assert_eq!(
                store.try_row::<Accessibility>(cell_id).and_then(|r| r.role()),
                Some(expected_cell_role)
            );
        }
    }
    let col_sort_btn_id = store
        .get_by_test_id("a11y-col-latency-sort")
        .expect("a11y-col-latency-sort");
    assert_eq!(
        store.parent(col_sort_btn_id),
        Some(col_id),
        "sortable columnheader button must live inside role=columnheader"
    );
    let summary_id = store.get_by_test_id("a11y-table-summary").expect("a11y-table-summary");
    let rank_list_id = store.get_by_test_id("a11y-rank-list").expect("a11y-rank-list");
    let disclosure_id = store.get_by_test_id("a11y-disclosure-body").expect("a11y-disclosure-body");
    assert_ne!(store.parent(summary_id), Some(table_id));
    assert_ne!(store.parent(rank_list_id), Some(table_id));
    assert_ne!(store.parent(disclosure_id), Some(table_id));
    assert_eq!(
        store.try_row::<Accessibility>(rank_list_id).and_then(|r| r.role()),
        Some(AriaRole::List)
    );
    assert_eq!(store.parent(rank_id), Some(rank_list_id));
    assert_eq!(
        store.try_row::<Accessibility>(disclosure_id).and_then(|r| r.role()),
        Some(AriaRole::Region)
    );
    assert_eq!(
        store.try_row::<Accessibility>(disclosure_id).map(|r| r.label()),
        Some("Bridge contract details")
    );

    press_test_id(app.surface_mut(), "action-toggle-sort").expect("toggle sort");
    flush(&mut app);
    assert!(a11y_text(&app, "a11y-status-line").contains("Sort: descending"));
    assert!(a11y_text(&app, "a11y-table-summary").contains("Top row: Web Chrome (9 ms)"));
    assert_eq!(
        app.surface()
            .store()
            .try_row::<TableSemantics>(col_id)
            .and_then(|r| r.sort()),
        Some(AriaSortDirection::Descending)
    );
    assert_eq!(
        app.surface()
            .store()
            .try_row::<SetSemantics>(rank_id)
            .map(|r| (r.pos_in_set(), r.set_size())),
        Some((3, 3))
    );

    press_test_id(app.surface_mut(), "a11y-col-latency-sort").expect("columnheader sort button");
    flush(&mut app);
    assert_eq!(
        app.surface()
            .store()
            .try_row::<TableSemantics>(col_id)
            .and_then(|r| r.sort()),
        Some(AriaSortDirection::Ascending)
    );
    press_test_id(app.surface_mut(), "a11y-col-latency-sort").expect("columnheader sort button #2");
    flush(&mut app);
    assert_eq!(
        app.surface()
            .store()
            .try_row::<TableSemantics>(col_id)
            .and_then(|r| r.sort()),
        Some(AriaSortDirection::Descending)
    );

    press_test_id(app.surface_mut(), "action-toggle-details").expect("toggle details");
    press_test_id(app.surface_mut(), "action-toggle-live").expect("toggle live");
    flush(&mut app);
    assert!(a11y_text(&app, "a11y-status-line").contains("Details: expanded"));
    assert!(a11y_text(&app, "a11y-status-line").contains("Live: assertive"));
    assert!(a11y_text(&app, "a11y-disclosure-body").contains("O(dirty) XXH64"));
    let details_btn_id = app
        .surface()
        .store()
        .get_by_test_id("action-toggle-details")
        .expect("action-toggle-details");
    assert_eq!(
        app.surface()
            .store()
            .try_row::<Accessibility>(details_btn_id)
            .and_then(|r| r.expanded()),
        Some(AriaTriState::True)
    );
    let inspector_id = app
        .surface()
        .store()
        .get_by_test_id("a11y-inspector")
        .expect("a11y-inspector");
    assert_eq!(
        app.surface()
            .store()
            .try_row::<Accessibility>(inspector_id)
            .and_then(|r| r.live()),
        Some(AriaLive::Assertive)
    );

    press_test_id(app.surface_mut(), "action-run-audit").expect("run audit");
    flush(&mut app);
    let probe = a11y_text(&app, "a11y-probe-summary");
    assert!(probe.contains("sort=Some(Descending)"));
    assert!(probe.contains("click=true"));
    assert!(probe.contains("stale_rejected=true"));
}

#[test]
fn live_accesskit_audit_projects_both_sort_directions_and_rejects_stale_epochs() {
    let asc = run_live_accesskit_audit(AriaSortDirection::Ascending);
    assert!(asc.full_node_count >= 3);
    assert_eq!(asc.table_sort_projected, Some(accesskit::SortDirection::Ascending));
    assert!(asc.click_translated_ok);
    assert!(asc.stale_epoch_rejected);

    let desc = run_live_accesskit_audit(AriaSortDirection::Descending);
    assert_eq!(desc.table_sort_projected, Some(accesskit::SortDirection::Descending));
    assert!(desc.click_translated_ok);
    assert!(desc.stale_epoch_rejected);
}
