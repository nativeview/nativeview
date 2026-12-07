// Standalone opt-in `nv.checkbox` GTK4 `NativeViewComponent` plugin (`GtkCheckButton`).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::checkbox_gtk {

/// Creates the `nv.checkbox` GTK4 `NativeViewComponent` plugin (`GtkCheckButton` on subtag `0`,
/// `GtkFixed` child-deferral container on subtag `1`, tri-state active/inconsistent sync,
/// controlled snapback, scoped CSS for `tint`/`Visual`/`Typography`, and accessible semantics).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_checkbox_component();

}  // namespace nv::checkbox_gtk
