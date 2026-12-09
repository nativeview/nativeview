// Standalone opt-in `nv.blur_surface` Qt 6 `NativeViewComponent` plugins (Qt Widgets with
// `QGraphicsBlurEffect` + clipped backdrop tint, and optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/component.hpp>

#include <memory>

namespace nv::blur_qt {

/// Creates the Qt Widgets `nv.blur_surface` `QtWidgetNativeViewComponent`.
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_blur_component();

/// Creates the Qt Quick `nv.blur_surface` `QtQuickNativeViewComponent` (`nullptr` when Qt Quick is
/// not enabled in the build).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_blur_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_blur_component() {
  return {make_widget_blur_component(), make_quick_blur_component()};
}

}  // namespace nv::blur_qt
