// Standalone opt-in `nv.segmented_control` GTK4 `NativeViewComponent` plugin (`.linked` `GtkBox` of `GtkToggleButton`s).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::segmented_control_gtk {

/// Creates the `nv.segmented_control` GTK4 `NativeViewComponent` plugin (`.linked` horizontal
/// `GtkBox` of `GtkToggleButton`s on subtag `0`, `GtkFixed` child-deferral container on subtag `1`,
/// per-segment sensitivity, controlled snapback, `NV_SEGMENTED_CONTROL_EVENT_CHANGE` dispatch,
/// scoped CSS styling, and a11y semantics).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_segmented_control_component();

}  // namespace nv::segmented_control_gtk
