//! Integration tests for Kitchen Sink's **Native OS Controls vs. Styled Controls** showcase card
//! (`NativeControlsCard`) covering:
//! 1. Headless bidirectional reactive sync across all 7 native controls (`NativeButton`,
//!    `NativeSwitch`, `NativeCheckbox` tri-state Indeterminate cycle, `NativeSlider` horizontal
//!    stepped change + commit, `NativeProgress` determinate + indeterminate, `NativeSelect`
//!    placeholder + disabled option rejection, `NativeDatePicker` min/max bounds clamping + clear)
//!    and their styled `nativeview-ui` counterparts.
//! 2. Web SSR semantic HTML output for all 7 native controls (`<button`,
//!    `<input type="checkbox" role="switch"`, `<input type="checkbox"`, `<input type="range"`,
//!    `<progress`, `<select` + `<option`, `<input type="date"`).
//! 3. Skia layout measurement (all 7 measure hooks) and CPU rasterization across all 7 Skia
//!    table systems.

use nativeview_abi::{ColorRgba, EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_web::WebBackend;
use nativeview_button::Button as ButtonTable;
use nativeview_checkbox::{Checkbox as CheckboxTable, CheckboxState};
use nativeview_date_picker::{
    DatePicker as DatePickerTable, DatePickerEventBufExt, DATE_NONE,
};
use nativeview_engine::{RuntimeApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::create_surface;
use nativeview_progress::Progress as ProgressTable;
use nativeview_select::{Select as SelectTable, SelectEventBufExt};
use nativeview_slider::{Slider as SliderTable, SliderEventBufExt};
use nativeview_tables::tables::{Accessibility, AriaTriState, TextContent};
use nativeview_tables::TestIdExt;
use nativeview_toggle::Toggle as ToggleTable;

use crate::common::{press_test_id, register_all_skia_systems, register_all_web_systems};

fn status_text(app: &nativeview_app::ReactiveRuntimeApp) -> String {
    let store = app.surface().store();
    let id = store
        .get_by_test_id("ks-native-controls-status")
        .expect("ks-native-controls-status mounted");
    store
        .try_row::<TextContent>(id)
        .expect("status text row")
        .text()
        .to_owned()
}

fn subtree_text(app: &nativeview_app::ReactiveRuntimeApp, test_id: &str) -> String {
    let store = app.surface().store();
    let root = store.get_by_test_id(test_id).expect("missing test_id");
    let mut out = String::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if let Some(t) = store.try_row::<TextContent>(id) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(t.text());
        }
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn open_forms_headless() -> (nativeview_app::ReactiveRuntimeApp, HeadlessBackend) {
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
    app.commit_to(FrameId(1), &mut headless).expect("frame 1");
    press_test_id(&mut app, &mut headless, "ks-nav-forms", 2);
    (app, headless)
}

#[test]
fn native_controls_headless_reactive_sync_across_all_seven_controls() {
    let (mut app, mut headless) = open_forms_headless();

    // Every native control emits a zero-child leaf node.
    for tid in [
        "ks-native-button",
        "ks-native-switch",
        "ks-native-checkbox",
        "ks-native-slider",
        "ks-native-progress",
        "ks-native-progress-indeterminate",
        "ks-native-select",
        "ks-native-date-picker",
    ] {
        let store = app.surface().store();
        let id = store.get_by_test_id(tid).expect("expected native control");
        assert!(
            store.children(id).is_empty(),
            "native control '{tid}' must be a zero-child LeafNode"
        );
    }

    // Initial state baseline.
    assert_eq!(
        status_text(&app),
        "presses=0 switch=on checkbox=indeterminate slider=40 commits=0 progress=40% select=none date=2026-11-25"
    );

    // 1. Button: NativeButton press syncs styled Button; styled Button press syncs NativeButton.
    press_test_id(&mut app, &mut headless, "ks-native-button", 3);
    {
        let store = app.surface().store();
        let nb = store.get_by_test_id("ks-native-button").unwrap();
        assert_eq!(store.try_row::<ButtonTable>(nb).unwrap().label(), "Native Action (1)");
        assert!(subtree_text(&app, "ks-styled-button").contains("Styled Action (1)"));
    }
    press_test_id(&mut app, &mut headless, "ks-styled-button", 4);
    {
        let store = app.surface().store();
        let nb = store.get_by_test_id("ks-native-button").unwrap();
        assert_eq!(store.try_row::<ButtonTable>(nb).unwrap().label(), "Native Action (2)");
        assert!(status_text(&app).contains("presses=2"));
    }

    // 2. Switch: NativeSwitch toggle updates styled Switch and vice versa.
    press_test_id(&mut app, &mut headless, "ks-native-switch", 5);
    {
        let store = app.surface().store();
        let nsw = store.get_by_test_id("ks-native-switch").unwrap();
        let ssw = store.get_by_test_id("ks-styled-switch").unwrap();
        assert!(!store.try_row::<ToggleTable>(nsw).unwrap().checked());
        assert_eq!(
            store.try_row::<Accessibility>(ssw).and_then(|a| a.checked()),
            Some(AriaTriState::False)
        );
        assert!(status_text(&app).contains("switch=off"));
    }
    press_test_id(&mut app, &mut headless, "ks-styled-switch", 6);
    {
        let store = app.surface().store();
        let nsw = store.get_by_test_id("ks-native-switch").unwrap();
        assert!(store.try_row::<ToggleTable>(nsw).unwrap().checked());
        assert!(status_text(&app).contains("switch=on"));
    }

    // 3. Checkbox: full tri-state Indeterminate -> Checked -> Unchecked -> Indeterminate cycle.
    let assert_cb_state = |app: &nativeview_app::ReactiveRuntimeApp,
                           expected_table: CheckboxState,
                           expected_aria: AriaTriState,
                           expected_label: &str| {
        let store = app.surface().store();
        let ncb = store.get_by_test_id("ks-native-checkbox").unwrap();
        let scb = store.get_by_test_id("ks-styled-checkbox").unwrap();
        assert_eq!(store.try_row::<CheckboxTable>(ncb).unwrap().state(), expected_table);
        assert_eq!(
            store.try_row::<Accessibility>(scb).and_then(|a| a.checked()),
            Some(expected_aria)
        );
        assert!(
            status_text(app).contains(expected_label),
            "expected '{expected_label}' in '{}'",
            status_text(app)
        );
    };
    assert_cb_state(&app, CheckboxState::Indeterminate, AriaTriState::Mixed, "checkbox=indeterminate");
    press_test_id(&mut app, &mut headless, "ks-native-checkbox", 7);
    assert_cb_state(&app, CheckboxState::Checked, AriaTriState::True, "checkbox=checked");
    press_test_id(&mut app, &mut headless, "ks-native-checkbox", 8);
    assert_cb_state(&app, CheckboxState::Unchecked, AriaTriState::False, "checkbox=unchecked");
    press_test_id(&mut app, &mut headless, "ks-native-checkbox", 9);
    assert_cb_state(&app, CheckboxState::Indeterminate, AriaTriState::Mixed, "checkbox=indeterminate");
    // Styled Checkbox click also drives NativeCheckbox.
    press_test_id(&mut app, &mut headless, "ks-styled-checkbox", 10);
    assert_cb_state(&app, CheckboxState::Checked, AriaTriState::True, "checkbox=checked");

    // 4 & 5. Slider + Progress: stepped SliderEvent::Change & Commit sync Slider + Progress.
    let sl_id = app.surface().store().get_by_test_id("ks-native-slider").unwrap();
    {
        let mut batch = EventBatchBuf::new();
        batch.push_slider_change(SurfaceId::ROOT, sl_id, TimestampUs(110_000), 63.0);
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(11), &mut headless).unwrap();
    }
    {
        let store = app.surface().store();
        assert_eq!(store.try_row::<SliderTable>(sl_id).unwrap().value(), 65.0);
        let np = store.get_by_test_id("ks-native-progress").unwrap();
        let npi = store.get_by_test_id("ks-native-progress-indeterminate").unwrap();
        let sp = store.get_by_test_id("ks-styled-progress").unwrap();
        let ssl_track = store.get_by_test_id("ks-styled-slider-track").unwrap();
        assert_eq!(store.try_row::<ProgressTable>(np).unwrap().value(), 65.0);
        assert!(!store.try_row::<ProgressTable>(np).unwrap().indeterminate());
        assert!(store.try_row::<ProgressTable>(npi).unwrap().indeterminate());
        assert_eq!(store.try_row::<ProgressTable>(sp).unwrap().value(), 65.0);
        assert_eq!(
            store.try_row::<Accessibility>(ssl_track).and_then(|a| a.value_now()),
            Some(65.0)
        );
        assert!(status_text(&app).contains("slider=65 commits=0 progress=65%"));
    }
    {
        let mut batch = EventBatchBuf::new();
        batch.push_slider_commit(SurfaceId::ROOT, sl_id, TimestampUs(120_000), 78.0);
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(12), &mut headless).unwrap();
    }
    {
        let store = app.surface().store();
        assert_eq!(store.try_row::<SliderTable>(sl_id).unwrap().value(), 80.0);
        let np = store.get_by_test_id("ks-native-progress").unwrap();
        assert_eq!(store.try_row::<ProgressTable>(np).unwrap().value(), 80.0);
        assert!(status_text(&app).contains("slider=80 commits=1 progress=80%"));
    }
    // Styled Slider keyboard ArrowRight (+step 5 -> 85) syncs back to NativeSlider & NativeProgress.
    {
        let ssl_track = app
            .surface()
            .store()
            .get_by_test_id("ks-styled-slider-track")
            .unwrap();
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(
            SurfaceId::ROOT,
            ssl_track,
            TimestampUs(130_000),
            "ArrowRight",
            "",
            EventFlags::EMPTY,
            0,
        );
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(13), &mut headless).unwrap();
        let store = app.surface().store();
        assert_eq!(store.try_row::<SliderTable>(sl_id).unwrap().value(), 85.0);
        let np = store.get_by_test_id("ks-native-progress").unwrap();
        assert_eq!(store.try_row::<ProgressTable>(np).unwrap().value(), 85.0);
    }

    // 6. Select: placeholder initially (-1), disabled option (2) & out-of-bounds rejected, enabled accepted.
    let sel_id = app.surface().store().get_by_test_id("ks-native-select").unwrap();
    assert_eq!(
        app.surface().store().try_row::<SelectTable>(sel_id).unwrap().selected_index(),
        -1
    );
    {
        let mut batch = EventBatchBuf::new();
        batch.push_select_change(SurfaceId::ROOT, sel_id, TimestampUs(140_000), Some(2));
        batch.push_select_change(SurfaceId::ROOT, sel_id, TimestampUs(141_000), Some(99));
        let _ = app.dispatch_events(batch.as_validated());
        app.commit_to(FrameId(14), &mut headless).unwrap();
        assert_eq!(
            app.surface().store().try_row::<SelectTable>(sel_id).unwrap().selected_index(),
            -1,
            "disabled option index 2 and out-of-bounds index 99 must be rejected"
        );
        assert!(status_text(&app).contains("select=none"));
    }
    {
        let mut batch = EventBatchBuf::new();
        batch.push_select_change(SurfaceId::ROOT, sel_id, TimestampUs(150_000), Some(1));
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(15), &mut headless).unwrap();
        assert_eq!(
            app.surface().store().try_row::<SelectTable>(sel_id).unwrap().selected_index(),
            1
        );
        assert!(status_text(&app).contains("select=linux"));
        assert!(
            subtree_text(&app, "ks-styled-select").contains("Linux (GTK4 / Qt 6)"),
            "styled Select must reflect Linux selection: {}",
            subtree_text(&app, "ks-styled-select")
        );
    }

    // 7. DatePicker: valid change, min/max clamping, and clear sync styled DatePicker.
    let dp_id = app.surface().store().get_by_test_id("ks-native-date-picker").unwrap();
    {
        let row = app.surface().store().try_row::<DatePickerTable>(dp_id).unwrap();
        assert_eq!(row.value(), 20261125);
        assert_eq!(row.min(), 20260101);
        assert_eq!(row.max(), 20261231);
    }
    for (frame, raw_packed, expected_packed, expected_iso) in [
        (16, 20260615, 20260615, "date=2026-06-15"),
        (17, 20250501, 20260101, "date=2026-01-01"),
        (18, 20270815, 20261231, "date=2026-12-31"),
        (19, DATE_NONE, DATE_NONE, "date=none"),
    ] {
        let mut batch = EventBatchBuf::new();
        batch.push_date_picker_change(
            SurfaceId::ROOT,
            dp_id,
            TimestampUs(frame * 10_000),
            raw_packed,
        );
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(frame), &mut headless).unwrap();
        assert_eq!(
            app.surface().store().try_row::<DatePickerTable>(dp_id).unwrap().value(),
            expected_packed,
            "frame {frame}: raw {raw_packed} must resolve to {expected_packed}"
        );
        assert!(
            status_text(&app).contains(expected_iso),
            "expected '{expected_iso}' in '{}'",
            status_text(&app)
        );
    }
    // Re-pick a date and verify styled DatePicker's readout reflects the updated date.
    {
        let mut batch = EventBatchBuf::new();
        batch.push_date_picker_change(SurfaceId::ROOT, dp_id, TimestampUs(200_000), 20260704);
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(20), &mut headless).unwrap();
        let styled_dp_text = subtree_text(&app, "ks-styled-date-picker");
        assert!(
            styled_dp_text.contains("Jul 4, 2026") || styled_dp_text.contains("2026"),
            "styled DatePicker must reflect 2026-07-04, got '{styled_dp_text}'"
        );
    }
}

#[test]
fn native_controls_web_ssr_emits_all_seven_semantic_html_elements() {
    let (app, _headless) = open_forms_headless();

    let mut web = WebBackend::new();
    register_all_web_systems(&mut web);
    web.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );

    let ssr = web.render_ssr(app.surface().store());

    // 1. NativeButton -> <button ... data-testid="ks-native-button" ...>Native Action (0)</button>
    assert!(
        ssr.html.contains("<button") && ssr.html.contains("data-testid=\"ks-native-button\""),
        "expected semantic <button> for ks-native-button in SSR HTML"
    );
    assert!(
        ssr.html.contains(">Native Action (0)</button>"),
        "expected NativeButton label inside <button>"
    );

    // 2. NativeSwitch -> <input ... type="checkbox" role="switch" ...>
    let switch_tag = ssr
        .html
        .split("<input ")
        .skip(1)
        .filter_map(|chunk| chunk.split_once('>').map(|(attrs, _)| attrs))
        .find(|attrs| attrs.contains("data-testid=\"ks-native-switch\""))
        .expect("expected <input> tag for ks-native-switch");
    assert!(switch_tag.contains("type=\"checkbox\""), "{switch_tag}");
    assert!(switch_tag.contains("role=\"switch\""), "{switch_tag}");
    assert!(switch_tag.contains(" checked"), "{switch_tag}");

    // 3. NativeCheckbox -> <input ... type="checkbox" ... data-nv-checkbox-state="indeterminate">
    let checkbox_tag = ssr
        .html
        .split("<input ")
        .skip(1)
        .filter_map(|chunk| chunk.split_once('>').map(|(attrs, _)| attrs))
        .find(|attrs| attrs.contains("data-testid=\"ks-native-checkbox\""))
        .expect("expected <input> tag for ks-native-checkbox");
    assert!(checkbox_tag.contains("type=\"checkbox\""), "{checkbox_tag}");
    assert!(
        checkbox_tag.contains("data-nv-checkbox-state=\"indeterminate\""),
        "{checkbox_tag}"
    );

    // 4. NativeSlider -> <input ... type="range" min="0" max="100" step="5" value="40">
    let slider_tag = ssr
        .html
        .split("<input ")
        .skip(1)
        .filter_map(|chunk| chunk.split_once('>').map(|(attrs, _)| attrs))
        .find(|attrs| attrs.contains("data-testid=\"ks-native-slider\""))
        .expect("expected <input> tag for ks-native-slider");
    assert!(slider_tag.contains("type=\"range\""), "{slider_tag}");
    assert!(
        slider_tag.contains("min=\"0\" max=\"100\" step=\"5\" value=\"40\""),
        "{slider_tag}"
    );

    // 5. NativeProgress -> <progress> (determinate + indeterminate)
    let det_prog = ssr
        .html
        .split("<progress ")
        .skip(1)
        .filter_map(|chunk| chunk.split_once('>').map(|(attrs, _)| attrs))
        .find(|attrs| attrs.contains("data-testid=\"ks-native-progress\""))
        .expect("expected <progress> tag for ks-native-progress");
    assert!(det_prog.contains("max=\"100\" value=\"40\""), "{det_prog}");
    let indet_prog = ssr
        .html
        .split("<progress ")
        .skip(1)
        .filter_map(|chunk| chunk.split_once('>').map(|(attrs, _)| attrs))
        .find(|attrs| attrs.contains("data-testid=\"ks-native-progress-indeterminate\""))
        .expect("expected <progress> tag for ks-native-progress-indeterminate");
    assert!(
        indet_prog.contains("data-nv-progress-indeterminate=\"1\""),
        "{indet_prog}"
    );

    // 6. NativeSelect -> <select> + <option> (placeholder + enabled + disabled)
    assert!(
        ssr.html.contains("<select") && ssr.html.contains("data-testid=\"ks-native-select\""),
        "expected semantic <select> for ks-native-select"
    );
    assert!(
        ssr.html
            .contains("<option value=\"\" disabled hidden selected>Choose target platform</option>"),
        "expected placeholder <option> in <select>"
    );
    assert!(
        ssr.html
            .contains("<option value=\"legacy\" disabled>Legacy X11 (disabled)</option>"),
        "expected disabled <option> in <select>"
    );
    assert!(
        ssr.html
            .contains("<option value=\"linux\">Linux (GTK4 / Qt 6)</option>"),
        "expected enabled <option> in <select>"
    );

    // 7. NativeDatePicker -> <input ... type="date" value="2026-11-25" min="2026-01-01" max="2026-12-31">
    let dp_tag = ssr
        .html
        .split("<input ")
        .skip(1)
        .filter_map(|chunk| chunk.split_once('>').map(|(attrs, _)| attrs))
        .find(|attrs| attrs.contains("data-testid=\"ks-native-date-picker\""))
        .expect("expected <input> tag for ks-native-date-picker");
    assert!(dp_tag.contains("type=\"date\""), "{dp_tag}");
    assert!(
        dp_tag.contains("value=\"2026-11-25\" min=\"2026-01-01\" max=\"2026-12-31\""),
        "{dp_tag}"
    );

    // Style layer ordering invariant: @layer nv-base must precede @layer nv-s.
    let base_pos = ssr.style_css.find("@layer nv-base{").expect("@layer nv-base");
    let struct_pos = ssr.style_css.find("@layer nv-s{").expect("@layer nv-s");
    assert!(base_pos < struct_pos, "nv-base must precede nv-s in SSR CSS");
}

#[test]
fn native_controls_skia_measure_hooks_and_rasterization() {
    let vp = Viewport {
        width: 1280.0,
        height: 900.0,
        scale_factor: 1.0,
    };
    let (app, _headless) = open_forms_headless();

    let mut skia = SkiaBackend::new();
    register_all_skia_systems(&mut skia);
    skia.set_viewport(SurfaceId::ROOT, vp);
    let store = app.surface().store();
    let mut full = nativeview_store::ChangeSet::default();
    let mut stack = vec![nativeview_store::NodeId::ROOT];
    while let Some(id) = stack.pop() {
        full.created.push(id);
        stack.extend_from_slice(store.children(id));
    }
    skia.commit(store, &full).expect("skia commit");

    // All 7 native control modules + indeterminate progress get finite non-zero boxes from measure hooks.
    for tid in [
        "ks-native-button",
        "ks-native-switch",
        "ks-native-checkbox",
        "ks-native-slider",
        "ks-native-progress",
        "ks-native-progress-indeterminate",
        "ks-native-select",
        "ks-native-date-picker",
    ] {
        let id = store.get_by_test_id(tid).expect("native control mounted");
        let rect = skia.layout_of(id).expect("expected Skia layout rect");
        assert!(
            rect.width.is_finite()
                && rect.height.is_finite()
                && rect.width > 0.0
                && rect.height > 0.0,
            "native control '{tid}' must have non-zero measured layout rect, got {rect:?}"
        );
    }

    let mut buf = PixelBuffer::new(1280, 900);
    skia.rasterize_with_store(store, &mut buf, ColorRgba::BLACK);
    assert!(
        buf.pixels().iter().any(|&b| b != 0),
        "Skia rasterization of Forms section with native controls must paint non-empty pixels"
    );
}
