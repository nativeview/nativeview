// Standalone opt-in `nv.date_picker` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QDateEdit`
// with calendar popup and optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <memory>

namespace nv::date_picker_qt {

/// Creates the Qt Widgets `nv.date_picker` `QtWidgetNativeViewComponent` (`QDateEdit` / child container).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_date_picker_component();

/// Creates the Qt Quick `nv.date_picker` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_date_picker_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_date_picker_component() {
  return {make_widget_date_picker_component(), make_quick_date_picker_component()};
}

}  // namespace nv::date_picker_qt
