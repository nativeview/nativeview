// Standalone opt-in `nve.text_input` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QLineEdit` /
// `QPlainTextEdit` and optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include "NveQtHost.hpp"

#include <memory>

namespace nve::text_input_qt {

/// Creates the Qt Widgets `nve.text_input` `QtWidgetNativeViewComponent` (`QLineEdit` / `QPlainTextEdit`).
[[nodiscard]] std::unique_ptr<nve::qt::QtWidgetNativeViewComponent> make_widget_text_input_component();

/// Creates the Qt Quick `nve.text_input` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nve::qt::QtQuickNativeViewComponent> make_quick_text_input_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nve::qt::QtNativeComponentBundle make_text_input_component() {
  return {make_widget_text_input_component(), make_quick_text_input_component()};
}

}  // namespace nve::text_input_qt
