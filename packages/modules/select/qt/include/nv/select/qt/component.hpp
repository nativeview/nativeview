// Standalone opt-in `nv.select` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QComboBox` and
// optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::select_qt {

/// Creates the Qt Widgets `nv.select` `QtWidgetNativeViewComponent` (`QComboBox` / child container).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_select_component();

/// Creates the Qt Quick `nv.select` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_select_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_select_component() {
  return {make_widget_select_component(), make_quick_select_component()};
}

}  // namespace nv::select_qt
