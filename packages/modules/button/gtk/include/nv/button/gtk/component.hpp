// Standalone opt-in `nv.button` GTK4 `NativeViewComponent` plugin (`GtkButton`).
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>

namespace nv::button_gtk {

/// Creates the `nv.button` GTK4 `NativeViewComponent` plugin (`GtkButton` with variant classes,
/// sensitivity/loading state, scoped CSS for `tint` and `Visual`/`Typography` overrides, visual
/// child container support, accessibility semantics, and `"clicked"` -> `simulate_press`).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_button_component();

}  // namespace nv::button_gtk
