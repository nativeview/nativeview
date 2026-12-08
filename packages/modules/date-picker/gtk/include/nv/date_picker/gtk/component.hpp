// Standalone opt-in `nv.date_picker` GTK4 `NativeViewComponent` plugin (`GtkMenuButton` + `GtkPopover` + `GtkCalendar`).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::date_picker_gtk {

/// Creates the `nv.date_picker` GTK4 `NativeViewComponent` plugin (`GtkMenuButton` + `GtkPopover`
/// + `GtkCalendar` on subtag `0`, `GtkFixed` child-deferral container on subtag `1`, date bounds
/// clamping, controlled snapback, `NV_DATE_PICKER_EVENT_CHANGE` dispatch, scoped CSS, and a11y).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_date_picker_component();

}  // namespace nv::date_picker_gtk
