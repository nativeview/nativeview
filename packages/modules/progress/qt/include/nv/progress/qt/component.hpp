// Standalone opt-in `nv.progress` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QProgressBar`
// and optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::progress_qt {

/// Creates the Qt Widgets `nv.progress` `QtWidgetNativeViewComponent` (`QProgressBar` / child container).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_progress_component();

/// Creates the Qt Quick `nv.progress` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_progress_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_progress_component() {
  return {make_widget_progress_component(), make_quick_progress_component()};
}

}  // namespace nv::progress_qt
