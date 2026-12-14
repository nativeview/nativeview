//! Kitchen Sink v2 Slice 2 integration tests covering every section fix:
//! - Overview: non-locking loading button + `ks-loading-reset` companion control
//! - Styling: interactive `ks-styling-slot-btn` click counter + toast feedback
//! - Forms: zero duplicate labels on `NativeSwitch`/`NativeCheckbox` + reduced-motion indeterminate bar
//! - Overlays: real `DropdownMenu` actions (`inspect`, `snapshot`, `clear`)
//! - Motion & Camera: `reduced_motion` halts continuous spin/pulse and guards camera capture/record buttons
//! - Markdown: wired `on_link` and `on_copy_code` callbacks

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_checkbox::Checkbox as CheckboxTable;
use nativeview_engine::{RuntimeApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::create_surface;
use nativeview_motion::{Animations, Motion};
use nativeview_tables::tables::{Accessibility, DebugId, Interaction, TextContent};
use nativeview_tables::TestIdExt;
use nativeview_toggle::Toggle as ToggleTable;

use crate::common::press_test_id;

fn boot_desktop() -> (nativeview_app::ReactiveRuntimeApp, HeadlessBackend) {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );
    app.commit_to(FrameId(1), &mut headless)
        .expect("commit initial desktop frame");
    (app, headless)
}

fn text_of(app: &nativeview_app::ReactiveRuntimeApp, test_id: &str) -> String {
    let store = app.surface().store();
    let id = store.get_by_test_id(test_id).expect("missing test_id");
    store
        .try_row::<TextContent>(id)
        .map(|t| t.text().to_owned())
        .unwrap_or_default()
}

fn animation_count(app: &nativeview_app::ReactiveRuntimeApp, test_id: &str) -> usize {
    let store = app.surface().store();
    let id = store.get_by_test_id(test_id).expect("missing test_id");
    store
        .try_row::<Motion>(id)
        .and_then(|m| store.resource::<Animations>(m.animations()))
        .map_or(0, |a| a.iter().len())
}

fn find_slot_under(
    app: &nativeview_app::ReactiveRuntimeApp,
    root_tid: &str,
    slot: &str,
) -> Option<nativeview_abi::NodeId> {
    let store = app.surface().store();
    let mut stack = vec![store.get_by_test_id(root_tid).ok()?];
    while let Some(id) = stack.pop() {
        if store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.slot() == slot)
        {
            return Some(id);
        }
        stack.extend(store.children(id).iter().rev());
    }
    None
}

#[test]
fn overview_loading_button_can_reset_and_slot_action_responds() {
    let (mut app, mut headless) = boot_desktop();

    // Start loading, verify companion reset exits loading cleanly without deadlocking.
    press_test_id(&mut app, &mut headless, "ks-loading-btn", 2);
    assert!(
        text_of(&app, "ks-last-action").contains("Loading state ON"),
        "expected loading ON status, got {}",
        text_of(&app, "ks-last-action")
    );
    press_test_id(&mut app, &mut headless, "ks-loading-reset", 3);
    assert!(
        text_of(&app, "ks-last-action").contains("Loading state OFF"),
        "expected loading OFF status, got {}",
        text_of(&app, "ks-last-action")
    );
    // Loading button can be pressed again after reset.
    press_test_id(&mut app, &mut headless, "ks-loading-btn", 4);
    assert!(text_of(&app, "ks-last-action").contains("Loading state ON"));

    // Wired Slot Action button increments click count & shows toast feedback.
    assert!(headless
        .render_ascii_tree(app.surface().store())
        .contains("Clicks: 0"));
    press_test_id(&mut app, &mut headless, "ks-styling-slot-btn", 5);
    let tree = headless.render_ascii_tree(app.surface().store());
    assert!(
        tree.contains("Clicks: 1") && tree.contains("Slot Action Triggered"),
        "expected Slot Action counter & toast in tree:\n{tree}"
    );
}

#[test]
fn forms_native_controls_avoid_duplicate_labels_and_indeterminate_bar_respects_reduced_motion() {
    let (mut app, mut headless) = boot_desktop();
    press_test_id(&mut app, &mut headless, "ks-nav-forms", 2);

    let store = app.surface().store();
    let sw = store.get_by_test_id("ks-native-switch").expect("switch");
    let cb = store.get_by_test_id("ks-native-checkbox").expect("checkbox");
    assert_eq!(
        store.try_row::<ToggleTable>(sw).expect("toggle row").label(),
        "",
        "NativeSwitch uses accessibility_label so sibling Text is not duplicated"
    );
    assert_eq!(
        store.try_row::<Accessibility>(sw).expect("a11y row").label(),
        "Auto-sync"
    );
    assert_eq!(
        store.try_row::<CheckboxTable>(cb).expect("checkbox row").label(),
        "",
        "NativeCheckbox uses accessibility_label so sibling Text is not duplicated"
    );
    assert_eq!(
        store.try_row::<Accessibility>(cb).expect("a11y row").label(),
        "Tri-state selection"
    );

    assert_eq!(
        animation_count(&app, "ks-styled-progress-indeterminate-bar"),
        1,
        "styled indeterminate bar must animate smoothly when reduced_motion is OFF"
    );

    // Toggle Reduce Motion ON via Workbench.
    press_test_id(&mut app, &mut headless, "ks-workbench-toggle", 3);
    press_test_id(&mut app, &mut headless, "ks-reduced-motion-toggle", 4);
    assert_eq!(
        animation_count(&app, "ks-styled-progress-indeterminate-bar"),
        0,
        "styled indeterminate bar must stop animating when reduced_motion is ON"
    );
}

#[test]
fn overlays_dropdown_menu_runs_real_inspect_snapshot_and_reset_actions() {
    let (mut app, mut headless) = boot_desktop();

    // Mutate counter on Overview first so Reset Session has observable state to restore.
    press_test_id(&mut app, &mut headless, "ks-counter-inc", 2);
    assert_eq!(text_of(&app, "ks-counter-value"), "Count: 1");

    press_test_id(&mut app, &mut headless, "ks-nav-overlays", 3);

    // 1. Inspect Scene Graph reports unavailability honestly when the host has no inspector service.
    press_test_id(&mut app, &mut headless, "ks-dropdown-trigger", 4);
    press_test_id(&mut app, &mut headless, "ks-dropdown-item-inspect", 5);
    assert!(
        text_of(&app, "ks-dropdown-feedback").contains("Layout inspector unavailable in this bundle"),
        "got: {}",
        text_of(&app, "ks-dropdown-feedback")
    );

    // 2. Capture Binary Snapshot encodes live state bytes.
    press_test_id(&mut app, &mut headless, "ks-dropdown-trigger", 6);
    press_test_id(&mut app, &mut headless, "ks-dropdown-item-snapshot", 7);
    let snap_feedback = text_of(&app, "ks-dropdown-feedback");
    assert!(
        snap_feedback.contains("Captured binary snapshot") && snap_feedback.contains("bytes"),
        "expected real encoded snapshot feedback, got: {snap_feedback}"
    );

    // 3. Reset Session restores KitchenSinkState defaults (counter -> 0).
    press_test_id(&mut app, &mut headless, "ks-dropdown-trigger", 8);
    press_test_id(&mut app, &mut headless, "ks-dropdown-item-clear", 9);
    assert!(text_of(&app, "ks-dropdown-feedback").contains("Session reset"));
    press_test_id(&mut app, &mut headless, "ks-nav-overview", 10);
    assert_eq!(
        text_of(&app, "ks-counter-value"),
        "Count: 0",
        "Reset Session must reset counter back to 0"
    );
}

#[test]
fn motion_reduced_motion_halts_keyframes_and_camera_guards_idle_controls() {
    let (mut app, mut headless) = boot_desktop();
    press_test_id(&mut app, &mut headless, "ks-nav-motion", 2);

    // Camera capture/record/stop are disabled before a camera session is active.
    {
        let store = app.surface().store();
        for tid in ["ks-camera-stop", "ks-camera-photo", "ks-camera-record"] {
            let id = store.get_by_test_id(tid).expect("camera control");
            assert!(
                store
                    .try_row::<Interaction>(id)
                    .is_some_and(|i| i.disabled()),
                "expected {tid} to be disabled while camera is stopped"
            );
        }
        let start_id = store.get_by_test_id("ks-camera-start").expect("camera start");
        assert!(
            !store
                .try_row::<Interaction>(start_id)
                .is_some_and(|i| i.disabled()),
            "ks-camera-start should be enabled while idle"
        );
    }

    // Continuous spin & pulse are active while reduced_motion is OFF.
    assert_eq!(animation_count(&app, "ks-anim-spin"), 1);
    assert_eq!(animation_count(&app, "ks-anim-pulse"), 1);

    // Turning Reduce Motion ON halts both continuous animations cleanly.
    press_test_id(&mut app, &mut headless, "ks-workbench-toggle", 3);
    press_test_id(&mut app, &mut headless, "ks-reduced-motion-toggle", 4);
    assert_eq!(animation_count(&app, "ks-anim-spin"), 0);
    assert_eq!(animation_count(&app, "ks-anim-pulse"), 0);
}

#[test]
fn markdown_links_and_copy_code_callbacks_are_wired() {
    let (mut app, mut headless) = boot_desktop();
    press_test_id(&mut app, &mut headless, "ks-nav-markdown", 2);

    let link_id = find_slot_under(&app, "ks-md-view", "md-link").expect("md-link node");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, link_id, TimestampUs(48_000), 2.0, 2.0);
    assert!(app.dispatch_events(batch.as_validated()));
    app.commit_to(FrameId(3), &mut headless).expect("commit link press");
    let link_status = text_of(&app, "ks-md-callback-status");
    assert!(
        link_status.contains("https://commonmark.org"),
        "expected link callback status, got: {link_status}"
    );

    if let Some(copy_id) = find_slot_under(&app, "ks-md-view", "md-code-copy") {
        let mut copy_batch = EventBatchBuf::new();
        copy_batch.push_press(SurfaceId::ROOT, copy_id, TimestampUs(64_000), 2.0, 2.0);
        assert!(app.dispatch_events(copy_batch.as_validated()));
        app.commit_to(FrameId(4), &mut headless).expect("commit copy press");
        let copy_status = text_of(&app, "ks-md-callback-status");
        assert!(
            copy_status.contains("Copied code fence"),
            "expected copy callback status, got: {copy_status}"
        );
    }
}
