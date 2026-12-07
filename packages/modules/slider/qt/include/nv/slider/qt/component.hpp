// Standalone opt-in `nv.slider` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QSlider` and
// optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::slider_qt {

/// Creates the Qt Widgets `nv.slider` `QtWidgetNativeViewComponent` (`QSlider` / child container).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_slider_component();

/// Creates the Qt Quick `nv.slider` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_slider_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_slider_component() {
  return {make_widget_slider_component(), make_quick_slider_component()};
}

}  // namespace nv::slider_qt
