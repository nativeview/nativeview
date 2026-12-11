//! Registers all standard terminal `TuiTableSystem` leaves and motion frame hooks for
//! `nativeview-tui-shell`.

use nativeview_backend_tui::TuiBackend;

pub(crate) fn register_tui_systems(backend: &mut TuiBackend) {
    nativeview_blur_tui::register_on(backend);
    nativeview_button_tui::register_on(backend);
    nativeview_camera_tui::register_on(backend);
    nativeview_canvas_tui::register_on(backend);
    nativeview_charts_tui::register_on(backend);
    nativeview_checkbox_tui::register_on(backend);
    nativeview_toggle_tui::register_on(backend);
    nativeview_select_tui::register_on(backend);
    nativeview_date_picker_tui::register_on(backend);
    nativeview_date_text_tui::register_on(backend);
    nativeview_time_picker_tui::register_on(backend);
    nativeview_color_picker_tui::register_on(backend);
    nativeview_gauge_tui::register_on(backend);
    nativeview_gpu_canvas_tui::register_on(backend);
    nativeview_image_tui::register_on(backend);
    nativeview_text_input_tui::register_on(backend);
    nativeview_shader_tui::register_on(backend);
    nativeview_slider_tui::register_on(backend);
    nativeview_progress_tui::register_on(backend);
    nativeview_stepper_tui::register_on(backend);
    nativeview_svg_tui::register_on(backend);
    nativeview_segmented_control_tui::register_on(backend);
    nativeview_video_tui::register_on(backend);
    backend.register_frame_hook(nativeview_motion::MotionDriver::new());
    backend.register_frame_hook(nativeview_motion::MotionValueHook::new(
        nativeview_motion::MotionValues::global(),
    ));
}
