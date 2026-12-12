//! Integration tests for Kitchen Sink's **Native OS Controls vs. Styled Controls** showcase card
//! (`NativeControlsCard`) covering headless bidirectional reactive sync across all 11 native
//! controls (`NativeButton`, `NativeSwitch`, `NativeCheckbox` tri-state Indeterminate cycle,
//! `NativeSlider` horizontal stepped change + commit, `NativeProgress` determinate +
//! indeterminate, `NativeSelect` placeholder + disabled option rejection, `NativeDatePicker`
//! min/max bounds clamping + clear, `NativeSegmentedControl` 4 segments + disabled segment
//! rejection, `NativeColorPicker` Change + Commit + swatch sync, plus `NativeTimePicker` and
//! `NativeStepper` in `native_controls_time_stepper.rs`) and their styled `nativeview-ui`
//! counterparts.
//!
//! Web SSR semantic HTML and Skia per-control rasterization tests live in
//! `native_controls_render.rs`.

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_button::Button as ButtonTable;
use nativeview_checkbox::{Checkbox as CheckboxTable, CheckboxState};
use nativeview_color_picker::{ColorPicker as ColorPickerTable, ColorPickerEventBufExt};
use nativeview_date_picker::{
    DatePicker as DatePickerTable, DatePickerEventBufExt, DATE_NONE,
};
use nativeview_engine::{RuntimeApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::create_surface;
use nativeview_progress::Progress as ProgressTable;
use nativeview_segmented_control::{
    read_segmented_options, SegmentedControl as SegmentedControlTable, SegmentedControlEventBufExt,
};
use nativeview_select::{Select as SelectTable, SelectEventBufExt};
use nativeview_slider::{Slider as SliderTable, SliderEventBufExt};
use nativeview_store::{Length, Rgba};
use nativeview_tables::tables::{Accessibility, AriaRole, AriaTriState, Interaction, Layout, TextContent};
use nativeview_tables::TestIdExt;
use nativeview_toggle::Toggle as ToggleTable;

use crate::common::press_test_id;

pub(crate) fn status_text(app: &nativeview_app::ReactiveRuntimeApp) -> String {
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

pub(crate) fn subtree_text(app: &nativeview_app::ReactiveRuntimeApp, test_id: &str) -> String {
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

pub(crate) fn open_forms_headless(
    vp: Viewport,
) -> (nativeview_app::ReactiveRuntimeApp, HeadlessBackend) {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, vp);
    app.commit_to(FrameId(1), &mut headless).expect("frame 1");
    press_test_id(&mut app, &mut headless, "ks-nav-forms", 2);
    (app, headless)
}

#[test]
fn native_controls_headless_reactive_sync_across_all_eleven_controls() {
    let (mut app, mut headless) = open_forms_headless(Viewport {
        width: 1280.0,
        height: 900.0,
        scale_factor: 1.0,
    });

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
        "ks-native-segmented",
        "ks-native-color-picker",
        "ks-native-time-picker",
        "ks-native-stepper",
    ] {
        let store = app.surface().store();
        let id = store.get_by_test_id(tid).expect("expected native control");
        assert!(
            store.children(id).is_empty(),
            "native control '{tid}' must be a zero-child LeafNode"
        );
    }

    // Initial state baseline.
    let init_color = nativeview_ui::Theme::LIGHT.status.accent.text;
    let init_hex = nativeview_ui::ColorHex::hex(init_color);
    let emerald_color = nativeview_ui::Theme::LIGHT.status.success.text;
    let emerald_hex = nativeview_ui::ColorHex::hex(emerald_color);
    assert_eq!(
        status_text(&app),
        format!("presses=0 switch=on checkbox=indeterminate slider=40 commits=0 progress=40% select=none date=2026-11-25 segment=day color={init_hex} color_commits=0 time=09:30 time_24h=0 stepper=3 stepper_commits=0")
    );

    // 1. Button: NativeButton press syncs styled Button; styled Button press syncs NativeButton.
    press_test_id(&mut app, &mut headless, "ks-native-button", 3);
    {
        let store = app.surface().store();
        let nb = store.get_by_test_id("ks-native-button").unwrap();
        assert_eq!(
            store.try_row::<ButtonTable>(nb).unwrap().label(),
            "Native Action (1)"
        );
        assert!(subtree_text(&app, "ks-styled-button").contains("Styled Action (1)"));
    }
    press_test_id(&mut app, &mut headless, "ks-styled-button", 4);
    {
        let store = app.surface().store();
        let nb = store.get_by_test_id("ks-native-button").unwrap();
        assert_eq!(
            store.try_row::<ButtonTable>(nb).unwrap().label(),
            "Native Action (2)"
        );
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
        assert_eq!(
            store.try_row::<CheckboxTable>(ncb).unwrap().state(),
            expected_table
        );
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
    assert_cb_state(
        &app,
        CheckboxState::Indeterminate,
        AriaTriState::Mixed,
        "checkbox=indeterminate",
    );
    press_test_id(&mut app, &mut headless, "ks-native-checkbox", 7);
    assert_cb_state(
        &app,
        CheckboxState::Checked,
        AriaTriState::True,
        "checkbox=checked",
    );
    press_test_id(&mut app, &mut headless, "ks-native-checkbox", 8);
    assert_cb_state(
        &app,
        CheckboxState::Unchecked,
        AriaTriState::False,
        "checkbox=unchecked",
    );
    press_test_id(&mut app, &mut headless, "ks-native-checkbox", 9);
    assert_cb_state(
        &app,
        CheckboxState::Indeterminate,
        AriaTriState::Mixed,
        "checkbox=indeterminate",
    );
    // Styled Checkbox click also drives NativeCheckbox.
    press_test_id(&mut app, &mut headless, "ks-styled-checkbox", 10);
    assert_cb_state(
        &app,
        CheckboxState::Checked,
        AriaTriState::True,
        "checkbox=checked",
    );

    // 4 & 5. Slider + Progress: stepped SliderEvent::Change & Commit sync Slider, NativeProgress,
    // and the custom composite styled progress bar (`ks-styled-progress` / `ks-styled-progress-fill`).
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
        let npi = store
            .get_by_test_id("ks-native-progress-indeterminate")
            .unwrap();
        let sp = store.get_by_test_id("ks-styled-progress").unwrap();
        let sp_fill = store.get_by_test_id("ks-styled-progress-fill").unwrap();
        let ssl_track = store.get_by_test_id("ks-styled-slider-track").unwrap();
        assert_eq!(store.try_row::<ProgressTable>(np).unwrap().value(), 65.0);
        assert!(!store.try_row::<ProgressTable>(np).unwrap().indeterminate());
        assert!(store.try_row::<ProgressTable>(npi).unwrap().indeterminate());
        // Styled progress is a custom composite bar (not an `nv.progress` leaf alias).
        assert!(store.try_row::<ProgressTable>(sp).is_none());
        assert!(!store.children(sp).is_empty());
        assert_eq!(
            store.try_row::<Accessibility>(sp).and_then(|a| a.value_now()),
            Some(65.0)
        );
        assert_eq!(
            store.try_row::<Layout>(sp_fill).unwrap().width(),
            Length::percent(65.0)
        );
        assert_eq!(
            store
                .try_row::<Accessibility>(ssl_track)
                .and_then(|a| a.value_now()),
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
        let sp_fill = store.get_by_test_id("ks-styled-progress-fill").unwrap();
        assert_eq!(store.try_row::<ProgressTable>(np).unwrap().value(), 80.0);
        assert_eq!(
            store.try_row::<Layout>(sp_fill).unwrap().width(),
            Length::percent(80.0)
        );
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
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: ssl_track, timestamp: TimestampUs(130_000), key: "ArrowRight", code: "", flags: EventFlags::EMPTY, key_code: 0 });
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(13), &mut headless).unwrap();
        let store = app.surface().store();
        assert_eq!(store.try_row::<SliderTable>(sl_id).unwrap().value(), 85.0);
        let np = store.get_by_test_id("ks-native-progress").unwrap();
        assert_eq!(store.try_row::<ProgressTable>(np).unwrap().value(), 85.0);
    }

    // 6. Select: placeholder initially (-1), disabled option (2) & out-of-bounds rejected,
    //    enabled NativeSelect -> styled Select, AND styled Select -> NativeSelect.
    let sel_id = app.surface().store().get_by_test_id("ks-native-select").unwrap();
    assert_eq!(
        app.surface()
            .store()
            .try_row::<SelectTable>(sel_id)
            .unwrap()
            .selected_index(),
        -1
    );
    {
        let mut batch = EventBatchBuf::new();
        batch.push_select_change(SurfaceId::ROOT, sel_id, TimestampUs(140_000), Some(2));
        batch.push_select_change(SurfaceId::ROOT, sel_id, TimestampUs(141_000), Some(99));
        let _ = app.dispatch_events(batch.as_validated());
        app.commit_to(FrameId(14), &mut headless).unwrap();
        assert_eq!(
            app.surface()
                .store()
                .try_row::<SelectTable>(sel_id)
                .unwrap()
                .selected_index(),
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
            app.surface()
                .store()
                .try_row::<SelectTable>(sel_id)
                .unwrap()
                .selected_index(),
            1
        );
        assert!(status_text(&app).contains("select=linux"));
        assert!(
            subtree_text(&app, "ks-styled-select").contains("Linux (GTK4 / Qt 6)"),
            "styled Select must reflect Linux selection: {}",
            subtree_text(&app, "ks-styled-select")
        );
    }
    // Styled Select -> NativeSelect: open trigger and select "windows" (index 3).
    press_test_id(&mut app, &mut headless, "ks-styled-select-trigger", 16);
    press_test_id(&mut app, &mut headless, "ks-styled-select-option-windows", 17);
    {
        let store = app.surface().store();
        assert_eq!(
            store.try_row::<SelectTable>(sel_id).unwrap().selected_index(),
            3,
            "selecting Windows in styled Select must update NativeSelect selected_index to 3"
        );
        assert!(
            status_text(&app).contains("select=windows"),
            "expected select=windows in '{}'",
            status_text(&app)
        );
    }

    // 7. DatePicker: valid change, min/max clamping, clear, and Styled DatePicker -> NativeDatePicker.
    let dp_id = app
        .surface()
        .store()
        .get_by_test_id("ks-native-date-picker")
        .unwrap();
    {
        let row = app.surface().store().try_row::<DatePickerTable>(dp_id).unwrap();
        assert_eq!(row.value(), 20261125);
        assert_eq!(row.min(), 20260101);
        assert_eq!(row.max(), 20261231);
    }
    for (frame, raw_packed, expected_packed, expected_iso) in [
        (18, 20260615, 20260615, "date=2026-06-15"),
        (19, 20250501, 20260101, "date=2026-01-01"),
        (20, 20270815, 20261231, "date=2026-12-31"),
        (21, DATE_NONE, DATE_NONE, "date=none"),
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
            app.surface()
                .store()
                .try_row::<DatePickerTable>(dp_id)
                .unwrap()
                .value(),
            expected_packed,
            "frame {frame}: raw {raw_packed} must resolve to {expected_packed}"
        );
        assert!(
            status_text(&app).contains(expected_iso),
            "expected '{expected_iso}' in '{}'",
            status_text(&app)
        );
    }
    // Re-pick 2026-07-04 on NativeDatePicker and verify styled DatePicker renders "Jul 4, 2026".
    {
        let mut batch = EventBatchBuf::new();
        batch.push_date_picker_change(SurfaceId::ROOT, dp_id, TimestampUs(220_000), 20260704);
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(22), &mut headless).unwrap();
        let styled_dp_text = subtree_text(&app, "ks-styled-date-picker-value");
        assert!(
            styled_dp_text.contains("Jul 4, 2026"),
            "styled DatePicker must format 2026-07-04 as 'Jul 4, 2026', got '{styled_dp_text}'"
        );
    }
    // Styled DatePicker -> NativeDatePicker: open July 2026 calendar and click 2026-07-15.
    press_test_id(&mut app, &mut headless, "ks-styled-date-picker-trigger", 23);
    press_test_id(&mut app, &mut headless, "ks-styled-date-picker-cell-2026-07-15", 24);
    {
        let store = app.surface().store();
        assert_eq!(
            store.try_row::<DatePickerTable>(dp_id).unwrap().value(),
            20260715,
            "picking 2026-07-15 in styled DatePicker must update NativeDatePicker to 20260715"
        );
        assert!(
            status_text(&app).contains("date=2026-07-15"),
            "expected date=2026-07-15 in '{}'",
            status_text(&app)
        );
    }

    // 8. SegmentedControl: initial index 0 ("day"), disabled index 3 & out-of-bounds rejected,
    //    NativeSegmentedControl -> styled segments, and styled segment -> NativeSegmentedControl.
    let seg_id = app
        .surface()
        .store()
        .get_by_test_id("ks-native-segmented")
        .unwrap();
    assert_eq!(
        app.surface()
            .store()
            .try_row::<SegmentedControlTable>(seg_id)
            .unwrap()
            .selected_index(),
        0
    );
    {
        let mut batch = EventBatchBuf::new();
        batch.push_segmented_control_change(SurfaceId::ROOT, seg_id, TimestampUs(250_000), Some(3));
        batch.push_segmented_control_change(SurfaceId::ROOT, seg_id, TimestampUs(251_000), Some(9));
        let _ = app.dispatch_events(batch.as_validated());
        app.commit_to(FrameId(25), &mut headless).unwrap();
        assert_eq!(
            app.surface()
                .store()
                .try_row::<SegmentedControlTable>(seg_id)
                .unwrap()
                .selected_index(),
            0,
            "disabled segment index 3 and out-of-bounds index 9 must be rejected"
        );
        assert!(status_text(&app).contains("segment=day "));
    }
    {
        let mut batch = EventBatchBuf::new();
        batch.push_segmented_control_change(SurfaceId::ROOT, seg_id, TimestampUs(260_000), Some(1));
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(26), &mut headless).unwrap();
        let store = app.surface().store();
        assert_eq!(
            store
                .try_row::<SegmentedControlTable>(seg_id)
                .unwrap()
                .selected_index(),
            1
        );
        let styled_week = store.get_by_test_id("ks-styled-segmented-week").unwrap();
        assert_eq!(
            store
                .try_row::<Accessibility>(styled_week)
                .and_then(|a| a.checked()),
            Some(AriaTriState::True)
        );
        assert!(status_text(&app).contains("segment=week "));
    }
    // Styled segment ("month") -> NativeSegmentedControl index 2, with roving tab_index + Arrow nav.
    press_test_id(&mut app, &mut headless, "ks-styled-segmented-month", 27);
    {
        let store = app.surface().store();
        assert_eq!(
            store
                .try_row::<SegmentedControlTable>(seg_id)
                .unwrap()
                .selected_index(),
            2,
            "pressing styled Month segment must update NativeSegmentedControl to index 2"
        );
        assert!(status_text(&app).contains("segment=month "));
        let styled_day = store.get_by_test_id("ks-styled-segmented-day").unwrap();
        let styled_month = store.get_by_test_id("ks-styled-segmented-month").unwrap();
        let styled_group = store.get_by_test_id("ks-styled-segmented").unwrap();
        assert!(store.try_row::<Interaction>(styled_group).unwrap().roving_focus_group());
        assert_eq!(store.try_row::<Interaction>(styled_month).unwrap().tab_index(), Some(0));
        assert_eq!(store.try_row::<Interaction>(styled_day).unwrap().tab_index(), Some(-1));
    }
    // Styled segment ArrowRight from Month skips disabled Year and wraps to Day.
    {
        let styled_month = app
            .surface()
            .store()
            .get_by_test_id("ks-styled-segmented-month")
            .unwrap();
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: styled_month, timestamp: TimestampUs(275_000), key: "ArrowRight", code: "", flags: EventFlags::EMPTY, key_code: 0 });
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(275), &mut headless).unwrap();
        let store = app.surface().store();
        assert_eq!(store.try_row::<SegmentedControlTable>(seg_id).unwrap().selected_index(), 0);
        let styled_day = store.get_by_test_id("ks-styled-segmented-day").unwrap();
        assert_eq!(store.try_row::<Interaction>(styled_day).unwrap().tab_index(), Some(0));
    }
    // Styled Row 9 has AriaRole::Group; toggling PseudoLocalizer updates NativeSegmentedControl options too.
    {
        let store = app.surface().store();
        let cp_group = store.get_by_test_id("ks-styled-color-picker").unwrap();
        assert_eq!(
            store.try_row::<Accessibility>(cp_group).and_then(|a| a.role()),
            Some(AriaRole::Group)
        );
    }
    press_test_id(&mut app, &mut headless, "ks-workbench-toggle", 275);
    press_test_id(&mut app, &mut headless, "ks-pseudo-toggle", 276);
    {
        let store = app.surface().store();
        let row = store.try_row::<SegmentedControlTable>(seg_id).unwrap();
        let opts = read_segmented_options(store, row.options()).expect("pseudo options");
        assert_ne!(opts.get(0).unwrap().label, "Day", "PseudoLocalizer must localize NativeSegmentedControl options");
        assert_eq!(opts.get(0).unwrap().label, subtree_text(&app, "ks-styled-segmented-day"));
    }
    press_test_id(&mut app, &mut headless, "ks-pseudo-toggle", 277);
    press_test_id(&mut app, &mut headless, "ks-workbench-toggle", 278);

    // 9. ColorPicker: initial Theme::LIGHT accent, Change + Commit -> styled hex readout, and styled swatch -> NativeColorPicker.
    let cp_id = app
        .surface()
        .store()
        .get_by_test_id("ks-native-color-picker")
        .unwrap();
    assert_eq!(
        app.surface()
            .store()
            .try_row::<ColorPickerTable>(cp_id)
            .unwrap()
            .value(),
        Rgba::new(init_color.r, init_color.g, init_color.b, init_color.a)
    );
    {
        let mut batch = EventBatchBuf::new();
        batch.push_color_picker_change(
            SurfaceId::ROOT,
            cp_id,
            TimestampUs(280_000),
            Rgba::rgb(0x7C, 0x3A, 0xED),
        );
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(28), &mut headless).unwrap();
        assert_eq!(
            app.surface()
                .store()
                .try_row::<ColorPickerTable>(cp_id)
                .unwrap()
                .value(),
            Rgba::rgb(0x7C, 0x3A, 0xED)
        );
        assert_eq!(subtree_text(&app, "ks-styled-color-hex"), "#7c3aed");
        assert!(status_text(&app).contains("color=#7c3aed color_commits=0"));
    }
    {
        let mut batch = EventBatchBuf::new();
        batch.push_color_picker_commit(
            SurfaceId::ROOT,
            cp_id,
            TimestampUs(290_000),
            Rgba::rgb(0xE1, 0x1D, 0x48),
        );
        assert!(app.dispatch_events(batch.as_validated()));
        app.commit_to(FrameId(29), &mut headless).unwrap();
        assert_eq!(
            app.surface()
                .store()
                .try_row::<ColorPickerTable>(cp_id)
                .unwrap()
                .value(),
            Rgba::rgb(0xE1, 0x1D, 0x48)
        );
        assert_eq!(subtree_text(&app, "ks-styled-color-hex"), "#e11d48");
        assert!(status_text(&app).contains("color=#e11d48 color_commits=1"));
    }
    // Styled preset swatch (Emerald -> Theme::LIGHT.status.success.text) -> NativeColorPicker.
    press_test_id(&mut app, &mut headless, "ks-styled-color-preset-emerald", 30);
    {
        let store = app.surface().store();
        assert_eq!(
            store.try_row::<ColorPickerTable>(cp_id).unwrap().value(),
            Rgba::new(emerald_color.r, emerald_color.g, emerald_color.b, emerald_color.a),
            "clicking styled Emerald swatch must update NativeColorPicker to {emerald_hex}"
        );
        assert_eq!(subtree_text(&app, "ks-native-color-hex"), emerald_hex.to_string());
        assert_eq!(subtree_text(&app, "ks-styled-color-hex"), emerald_hex.to_string());
        assert!(status_text(&app).contains(&format!("color={emerald_hex} ")));
    }
}
