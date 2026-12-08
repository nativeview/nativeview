// Standalone opt-in `nv.color_picker` GTK4 `NativeViewComponent` plugin (`GtkColorDialogButton`).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::color_picker_gtk {

/// Creates the `nv.color_picker` GTK4 `NativeViewComponent` plugin (`GtkColorDialogButton` on
/// GTK >= 4.10 or `GtkColorButton` fallback on subtag `0`, `GtkFixed` child-deferral container on
/// subtag `1`, `supports_alpha` sync, controlled snapback, `NV_COLOR_PICKER_EVENT_CHANGE` +
/// `NV_COLOR_PICKER_EVENT_COMMIT` dispatch, scoped CSS styling, and a11y semantics).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_color_picker_component();

}  // namespace nv::color_picker_gtk
