// Standalone opt-in `nv.button` and `nv.pressable` Qt 6 `NativeViewComponent` plugins
// (Qt Widgets and optional Qt Quick).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>
#include <vector>

namespace nv::button_qt {

/// Creates the Qt Widgets `nv.button` `QtWidgetNativeViewComponent` (`QPushButton`).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_button_component();

/// Creates the Qt Quick `nv.button` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_button_component();

/// Creates the Qt Widgets `nv.pressable` `QtWidgetNativeViewComponent` (unstyled child-hosting
/// container with full `Visual`/`StateRules` box painting, pointer + Enter/Space activation,
/// focusability, disabled/loading guards, and button default accessibility semantics).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_pressable_component();

/// Creates the Qt Quick `nv.pressable` `QtQuickNativeViewComponent` (or `nullptr` when Qt Quick
/// is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_pressable_component();

/// Bundle returning Qt Widgets + Qt Quick `nv.button` plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_button_component() {
  return {make_widget_button_component(), make_quick_button_component()};
}

/// Bundle returning Qt Widgets + Qt Quick `nv.pressable` plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_pressable_component() {
  return {make_widget_pressable_component(), make_quick_pressable_component()};
}

/// Auto-catalog factory returning both `nv.button` and `nv.pressable` Qt Widgets + Qt Quick bundles.
[[nodiscard]] inline std::vector<nv::qt::QtNativeComponentBundle> make_button_components() {
  std::vector<nv::qt::QtNativeComponentBundle> out;
  out.reserve(2u);
  out.push_back(make_button_component());
  out.push_back(make_pressable_component());
  return out;
}

}  // namespace nv::button_qt
