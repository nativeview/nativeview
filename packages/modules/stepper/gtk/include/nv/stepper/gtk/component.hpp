// Standalone opt-in `nv.stepper` GTK4 `NativeViewComponent` plugin (`.linked` horizontal
// `GtkBox` of `−` / `+` `GtkButton`s).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::stepper_gtk {

/// Creates the `nv.stepper` GTK4 `NativeViewComponent` plugin (`.linked` horizontal `−`/`+`
/// `GtkButton` pair on subtag `0`, `GtkFixed` child-deferral container on subtag `1`, per-button
/// boundary sensitivity, wrapping, `NV_STEPPER_EVENT_CHANGE` + `COMMIT`, light/dark CSS, and a11y).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_stepper_component();

}  // namespace nv::stepper_gtk
