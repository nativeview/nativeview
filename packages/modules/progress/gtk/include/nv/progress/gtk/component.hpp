// Standalone opt-in `nv.progress` GTK4 `NativeViewComponent` plugin (`GtkProgressBar`).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::progress_gtk {

/// Creates the `nv.progress` GTK4 `NativeViewComponent` plugin (`GtkProgressBar` on subtag `0`,
/// `GtkFixed` child-deferral container on subtag `1`, scoped CSS for `tint` and `Visual` styles,
/// live pulsing/timer updates, and accessible progressbar semantics).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_progress_component();

}  // namespace nv::progress_gtk
