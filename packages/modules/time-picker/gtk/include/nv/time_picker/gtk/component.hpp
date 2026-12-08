// Standalone opt-in `nv.time_picker` GTK4 `NativeViewComponent` plugin (linked native
// `GtkSpinButton` hour/minute/second + AM/PM `GtkToggleButton` box).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::time_picker_gtk {

/// Creates the `nv.time_picker` GTK4 `NativeViewComponent` plugin (native `GtkSpinButton`
/// controls on subtag `0`, `GtkFixed` child-deferral container on subtag `1`, bounds clamping,
/// 12h/24h + optional seconds, controlled snapback, `NV_TIME_PICKER_EVENT_CHANGE` dispatch,
/// light/dark scoped CSS, and a11y).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_time_picker_component();

}  // namespace nv::time_picker_gtk
