//! Terminal (`TuiBackend`) helpers registering all standard TUI capability leaves, cell-sized
//! measure hooks, and motion compositor frame hooks.

use std::sync::Arc;

use nativeview_backend_tui::TuiBackend;
use nativeview_layout::StoreLayoutEngine;

/// Installs or clears the process-wide wake sink triggered when an async `ImageTuiSystem`
/// background fetch/decode finishes.
pub fn set_shared_image_wake_sink(sink: Option<Arc<dyn Fn() + Send + Sync>>) {
    nativeview_image_tui::set_shared_wake_sink(sink);
}

/// Registers all standard NativeView TUI module leaves (`ButtonTuiSystem`, `CanvasTuiSystem`,
/// `ChartsTuiSystem`, `CheckboxTuiSystem`, `ToggleTuiSystem`, `SelectTuiSystem`,
/// `DatePickerTuiSystem`, `DateTextTuiSystem`, `TimePickerTuiSystem`, `ColorPickerTuiSystem`,
/// `GaugeTuiSystem`, `GpuCanvasTuiSystem`, `ImageTuiSystem`, `TextInputTuiSystem`,
/// `ShaderTuiSystem`, `SliderTuiSystem`, `ProgressTuiSystem`, `StepperTuiSystem`,
/// `SvgTuiSystem`, `SegmentedControlTuiSystem`), their cell-multiple measure hooks, and
/// `MotionDriver` / `MotionValueHook` on `backend`.
pub fn register_standard_tui_systems<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    register_standard_tui_table_systems(backend);
    backend.register_frame_hook(nativeview_motion::MotionDriver::new());
    backend.register_frame_hook(nativeview_motion::MotionValueHook::new(
        nativeview_motion::MotionValues::global(),
    ));
}

/// Registers only the standard TUI `TuiTableSystem` leaves and cell-sized measure hooks (useful
/// when refreshing measure hooks after [`TuiBackend::set_cell_metrics`] without re-registering
/// frame hooks).
pub fn register_standard_tui_table_systems<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    nativeview_button_tui::register_on(backend);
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
}
