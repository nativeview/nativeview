//! Helpers shared by the Kitchen Sink integration test suite.

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::RuntimeApp;
use nativeview_store::NvTable;
use nativeview_tables::TestIdExt;
use nativeview_test_support::text::{TextScope, test_id_text};

/// Registers all Kitchen Sink Web table systems (HTML, accessibility, linking, media, text input,
/// and all 11 native OS controls) on `web`.
pub fn register_all_web_systems(web: &mut WebBackend) {
    let reg = web.table_registry_mut();
    #[cfg(feature = "web")]
    {
        nativeview_example_kitchen_sink_app::register_web_systems(reg);
    }
    #[cfg(not(feature = "web"))]
    {
        nativeview_web_html_web::register_web_html_systems(reg);
        nativeview_accessibility_web::register_accessibility_web_tables(reg);
        nativeview_linking_web::register_linking_web_tables(reg);
        nativeview_button_web::register(reg);
        nativeview_toggle_web::register(reg);
        nativeview_checkbox_web::register(reg);
        nativeview_slider_web::register(reg);
        nativeview_progress_web::register(reg);
        nativeview_select_web::register(reg);
        nativeview_date_picker_web::register(reg);
        nativeview_time_picker_web::register(reg);
        nativeview_stepper_web::register(reg);
        nativeview_segmented_control_web::register(reg);
        nativeview_color_picker_web::register(reg);
        reg.register(nativeview_image_web::ImageWebSystem::new());
        reg.register(nativeview_camera_web::CameraWebSystem::new());
        reg.register(nativeview_canvas_web::CanvasWebSystem::new());
        reg.register(nativeview_svg_web::SvgWebSystem);
        reg.register(nativeview_text_input_web::TextInputWebSystem::new());
    }
}

/// Registers the non-native-control Skia table systems plus all Kitchen Sink measure hooks
/// (including the 11 native control measure hooks) so layout geometry matches
/// [`register_all_skia_systems`] identically.
pub fn register_base_skia_systems_and_measure_hooks(skia: &mut SkiaBackend) {
    skia.register_table_system(nativeview_image_skia::ImageSkiaSystem::new());
    skia.register_table_system(nativeview_canvas_skia::CanvasSkiaSystem::new());
    skia.register_table_system(nativeview_svg_skia::SvgSkiaSystem);
    skia.register_table_system(nativeview_text_input_skia::TextInputSkiaSystem::new());
    skia.register_measure_hook(
        nativeview_image_skia::Image::slot(),
        Arc::new(nativeview_image_skia::ImageMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_svg_skia::SvgTable::slot(),
        Arc::new(nativeview_svg_skia::SvgMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_button::Button::slot(),
        Arc::new(nativeview_button::ButtonMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_toggle::Toggle::slot(),
        Arc::new(nativeview_toggle::ToggleMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_checkbox::Checkbox::slot(),
        Arc::new(nativeview_checkbox::CheckboxMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_slider::Slider::slot(),
        Arc::new(nativeview_slider::SliderMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_progress::Progress::slot(),
        Arc::new(nativeview_progress::ProgressMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_select::Select::slot(),
        Arc::new(nativeview_select::SelectMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_date_picker::DatePicker::slot(),
        Arc::new(nativeview_date_picker::DatePickerMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_segmented_control::SegmentedControl::slot(),
        Arc::new(nativeview_segmented_control::SegmentedControlMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_color_picker::ColorPicker::slot(),
        Arc::new(nativeview_color_picker::ColorPickerMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_time_picker::TimePicker::slot(),
        Arc::new(nativeview_time_picker::TimePickerMeasureHook),
    );
    skia.register_measure_hook(
        nativeview_stepper::Stepper::slot(),
        Arc::new(nativeview_stepper::StepperMeasureHook),
    );
}

/// Registers all Kitchen Sink Skia table systems (media, canvas, svg, text input, and all 11
/// native OS controls) plus all measure hooks on `skia`.
pub fn register_all_skia_systems(skia: &mut SkiaBackend) {
    register_base_skia_systems_and_measure_hooks(skia);
    nativeview_button_skia::register(skia.table_registry_mut());
    nativeview_toggle_skia::register(skia.table_registry_mut());
    nativeview_checkbox_skia::register(skia.table_registry_mut());
    nativeview_slider_skia::register(skia.table_registry_mut());
    nativeview_progress_skia::register(skia.table_registry_mut());
    nativeview_select_skia::register(skia.table_registry_mut());
    nativeview_date_picker_skia::register(skia.table_registry_mut());
    nativeview_time_picker_skia::register(skia.table_registry_mut());
    nativeview_stepper_skia::register(skia.table_registry_mut());
    nativeview_segmented_control_skia::register(skia.table_registry_mut());
    nativeview_color_picker_skia::register(skia.table_registry_mut());
}

/// Presses the node with `test_id` at its laid-out origin and commits the resulting frame.
pub fn press_test_id(
    surface: &mut nativeview_app::ReactiveRuntimeApp,
    backend: &mut HeadlessBackend,
    test_id: &str,
    frame_id: u64,
) {
    dispatch_press(surface, backend, test_id, frame_id);
    surface
        .commit_to(FrameId(frame_id), backend)
        .expect("commit test press frame");
}

/// Dispatches a press on the node with `test_id` (laid out by `backend`) without committing.
pub fn dispatch_press(
    surface: &mut nativeview_app::ReactiveRuntimeApp,
    backend: &HeadlessBackend,
    test_id: &str,
    frame_id: u64,
) {
    let id = surface
        .surface()
        .store()
        .get_by_test_id(test_id)
        .expect("exactly one node with this test_id");
    let rect = backend.layout_of(id).unwrap_or_default();
    let mut batch = EventBatchBuf::new();
    batch.push_press(
        SurfaceId::ROOT,
        id,
        TimestampUs(frame_id * 16_000),
        rect.x + 2.0,
        rect.y + 2.0,
    );
    let handled = surface.dispatch_events(batch.as_validated());
    assert!(handled, "expected press on '{test_id}' to be handled");
}

/// Text under the node with `test_id` in `app`'s surface, as `nativeview_test_support` reads it.
pub fn text_of(app: &nativeview_app::ReactiveRuntimeApp, test_id: &str) -> String {
    test_id_text(app.surface().store(), test_id, TextScope::All)
}
