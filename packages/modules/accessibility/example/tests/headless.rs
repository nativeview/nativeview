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
use nativeview_tables::tables::{Accessibility, AriaLive, AriaTriState, TextContent};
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
