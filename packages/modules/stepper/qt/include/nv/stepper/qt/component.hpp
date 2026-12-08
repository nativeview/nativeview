// Standalone opt-in `nv.stepper` Qt 6 `NativeViewComponent` plugins (Qt Widgets split `−` / `+`
// buttons and optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::stepper_qt {

/// Creates the Qt Widgets `nv.stepper` `QtWidgetNativeViewComponent` (split `−`/`+` buttons / child container).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_stepper_component();

/// Creates the Qt Quick `nv.stepper` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_stepper_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_stepper_component() {
  return {make_widget_stepper_component(), make_quick_stepper_component()};
}

}  // namespace nv::stepper_qt
