// Standalone opt-in `nv.checkbox` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QCheckBox` and
// optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::checkbox_qt {

/// Creates the Qt Widgets `nv.checkbox` `QtWidgetNativeViewComponent` (`QCheckBox` / child container).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_checkbox_component();

/// Creates the Qt Quick `nv.checkbox` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_checkbox_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_checkbox_component() {
  return {make_widget_checkbox_component(), make_quick_checkbox_component()};
}

}  // namespace nv::checkbox_qt
