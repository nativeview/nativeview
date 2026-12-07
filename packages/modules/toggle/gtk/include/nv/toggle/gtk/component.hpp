// Standalone opt-in `nv.toggle` GTK4 `NativeViewComponent` plugin (`GtkSwitch`).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::toggle_gtk {

/// Creates the `nv.toggle` GTK4 `NativeViewComponent` plugin (`GtkSwitch` on subtag `0`,
/// `GtkFixed` child-deferral container on subtag `1`, scoped CSS for `tint` and `Visual` styles,
/// accessible switch semantics, and single-dispatch press forwarding).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_toggle_component();

}  // namespace nv::toggle_gtk
