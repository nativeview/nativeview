// Standalone opt-in `nv.context_menu` Qt 6 `NativeViewComponent` plugins (`QMenu`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::context_menu_qt {

/// Creates the Qt Widgets `nv.context_menu` `QtWidgetNativeViewComponent` (`QMenu`).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_context_menu_component();

/// Creates the Qt Quick `nv.context_menu` `QtQuickNativeViewComponent` (or `nullptr` without Qt Quick).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_context_menu_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_context_menu_component() {
  return {make_widget_context_menu_component(), make_quick_context_menu_component()};
}

}  // namespace nv::context_menu_qt
