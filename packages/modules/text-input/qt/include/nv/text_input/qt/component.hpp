// Standalone opt-in `nv.text_input` Qt 6 `NativeViewComponent` plugins (Qt Widgets `QLineEdit` /
// `QPlainTextEdit` and optional Qt Quick `QQuickPaintedItem`).
#pragma once

#include <nv/qt/host.hpp>

#include <cstdint>
#include <memory>

namespace nv::qt {
class NvQtQuickItem;
}

namespace nv::text_input_qt {

/// Creates the Qt Widgets `nv.text_input` `QtWidgetNativeViewComponent` (`QLineEdit` / `QPlainTextEdit`).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_text_input_component();

/// Creates the Qt Quick `nv.text_input` `QtQuickNativeViewComponent` (`QQuickPaintedItem`, or
/// `nullptr` when Qt Quick is not built).
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_text_input_component();

/// Auto-catalog factory returning both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_text_input_component() {
  return {make_widget_text_input_component(), make_quick_text_input_component()};
}

/// Thread-safe count of `paint()` invocations observed on the Qt Quick `nv.text_input` child item
/// for `node_id` (`0` when absent or when Qt Quick is not built).
[[nodiscard]] uint64_t quick_paint_count_for_node(const nv::qt::NvQtQuickItem& item, uint32_t node_id) noexcept;

}  // namespace nv::text_input_qt
