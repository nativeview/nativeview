// Standalone opt-in `nv.slider` GTK4 `NativeViewComponent` plugin (`GtkScale`).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::slider_gtk {

/// Creates the `nv.slider` GTK4 `NativeViewComponent` plugin (`GtkScale` on subtag `0`,
/// `GtkFixed` child-deferral container on subtag `1`, horizontal/vertical orientation,
/// `NV_SLIDER_EVENT_CHANGE`/`NV_SLIDER_EVENT_COMMIT` dispatch, scoped CSS tint, and a11y semantics).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_slider_component();

}  // namespace nv::slider_gtk
