// Standalone opt-in `nv.button` and `nv.pressable` GTK4 `NativeViewComponent` plugins.
#pragma once

#include <nv/gtk/host.hpp>

#include <memory>
#include <vector>

namespace nv::button_gtk {

/// Creates the `nv.button` GTK4 `NativeViewComponent` plugin (`GtkButton` with variant classes,
/// sensitivity/loading state, scoped CSS for `tint` and `Visual`/`Typography` overrides, visual
/// child container support, accessibility semantics, and `"clicked"` -> `simulate_press`).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_button_component();

/// Creates the `nv.pressable` GTK4 `NativeViewComponent` plugin (unstyled child-hosting `GtkFixed`
/// with button default accessible role, sensitivity/focusability/loading semantics, and disabled
/// pointer/keyboard suppression while preserving full `Visual`/`StateRules` styling and children).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_pressable_component();

/// Auto-catalog factory returning both `nv.button` and `nv.pressable` GTK4 plugins.
[[nodiscard]] inline std::vector<std::unique_ptr<nv::gtk::GtkNativeViewComponent>> make_button_components() {
  std::vector<std::unique_ptr<nv::gtk::GtkNativeViewComponent>> out;
  out.reserve(2u);
  out.push_back(make_button_component());
  out.push_back(make_pressable_component());
  return out;
}

}  // namespace nv::button_gtk
