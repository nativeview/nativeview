//! Registers all standard and host-only terminal `TuiTableSystem` leaves and motion frame hooks
//! for `nativeview-tui-shell`.

use nativeview_backend_tui::TuiBackend;

pub(crate) fn register_tui_systems(backend: &mut TuiBackend) {
    nativeview::tui::register_standard_tui_systems(backend);
    nativeview_glass_tui::register_on(backend);
    nativeview_lottie_tui::register_on(backend);
    nativeview_particles_tui::register_on(backend);
    nativeview_camera_tui::register_on(backend);
    nativeview_video_tui::register_on(backend);
}
