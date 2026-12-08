// Standalone opt-in `nv.time_picker` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QTimeEdit`
// and optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::time_picker_qt {

/// Creates the Qt Widgets `nv.time_picker` `QtWidgetNativeViewComponent` (`QTimeEdit` / child container).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_time_picker_component();

/// Creates the Qt Quick `nv.time_picker` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_time_picker_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_time_picker_component() {
  return {make_widget_time_picker_component(), make_quick_time_picker_component()};
}

}  // namespace nv::time_picker_qt
