//! Terminal (`TuiBackend`) helpers registering all standard TUI capability leaves and cell-sized
//! measure hooks.

use nativeview_backend_tui::TuiBackend;
use nativeview_layout::StoreLayoutEngine;

/// Registers all standard NativeView TUI module leaves (`ButtonTuiSystem`, `CheckboxTuiSystem`,
/// `ToggleTuiSystem`, `SelectTuiSystem`, `DatePickerTuiSystem`, `TimePickerTuiSystem`,
/// `ColorPickerTuiSystem`) and their cell-multiple measure hooks on `backend`.
pub fn register_standard_tui_systems<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    nativeview_button_tui::register_on(backend);
    nativeview_checkbox_tui::register_on(backend);
    nativeview_toggle_tui::register_on(backend);
    nativeview_select_tui::register_on(backend);
    nativeview_date_picker_tui::register_on(backend);
    nativeview_time_picker_tui::register_on(backend);
    nativeview_color_picker_tui::register_on(backend);
}
