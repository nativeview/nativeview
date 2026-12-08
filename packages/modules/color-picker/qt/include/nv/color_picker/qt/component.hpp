// Standalone opt-in `nv.color_picker` Qt 6 `NativeViewComponent` plugins (Qt Widgets swatch
// `QPushButton` launching `QColorDialog`, and optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::color_picker_qt {

/// Creates the Qt Widgets `nv.color_picker` `QtWidgetNativeViewComponent`.
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_color_picker_component();

/// Creates the Qt Quick `nv.color_picker` `QtQuickNativeViewComponent` (or `nullptr` without Qt Quick).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_color_picker_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_color_picker_component() {
  return {make_widget_color_picker_component(), make_quick_color_picker_component()};
}

}  // namespace nv::color_picker_qt
