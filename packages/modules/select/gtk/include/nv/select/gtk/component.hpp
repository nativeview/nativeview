// Standalone opt-in `nv.select` GTK4 `NativeViewComponent` plugin (`GtkDropDown`).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::select_gtk {

/// Creates the `nv.select` GTK4 `NativeViewComponent` plugin (`GtkDropDown` backed by `GtkStringList`
/// on subtag `0`, `GtkFixed` child-deferral container on subtag `1`, disabled-option guard,
/// controlled snapback, `NV_SELECT_EVENT_CHANGE` dispatch, scoped CSS styling, and a11y semantics).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_select_component();

}  // namespace nv::select_gtk
