// Standalone opt-in `nv.segmented_control` Qt 6 `NativeViewComponent` plugins (Qt Widgets
// `QHBoxLayout` + `QButtonGroup` + checkable `QPushButton`s and optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::segmented_control_qt {

/// Creates the Qt Widgets `nv.segmented_control` `QtWidgetNativeViewComponent`.
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_segmented_control_component();

/// Creates the Qt Quick `nv.segmented_control` `QtQuickNativeViewComponent` (or `nullptr` without Qt Quick).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_segmented_control_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_segmented_control_component() {
  return {make_widget_segmented_control_component(), make_quick_segmented_control_component()};
}

}  // namespace nv::segmented_control_qt
