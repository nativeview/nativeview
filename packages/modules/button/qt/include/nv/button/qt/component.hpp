// Standalone opt-in `nv.button` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QPushButton` and
// optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::button_qt {

/// Creates the Qt Widgets `nv.button` `QtWidgetNativeViewComponent` (`QPushButton`).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_button_component();

/// Creates the Qt Quick `nv.button` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_button_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_button_component() {
  return {make_widget_button_component(), make_quick_button_component()};
}

}  // namespace nv::button_qt
