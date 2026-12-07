// Standalone opt-in `nv.toggle` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QCheckBox` and
// optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::toggle_qt {

/// Creates the Qt Widgets `nv.toggle` `QtWidgetNativeViewComponent` (`QCheckBox` / child container).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_toggle_component();

/// Creates the Qt Quick `nv.toggle` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_toggle_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_toggle_component() {
  return {make_widget_toggle_component(), make_quick_toggle_component()};
}

}  // namespace nv::toggle_qt
