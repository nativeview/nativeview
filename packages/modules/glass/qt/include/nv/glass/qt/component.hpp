// Opt-in `nv.glass` Qt 6 `NativeViewComponent` plugins (Qt Widgets & Qt Quick) rendering
// backdrop blur + saturation tint wash + dual-angle specular rim highlights.
#pragma once

#include <nv/glass/qt/glass_widget.hpp>
#include <nv/qt/component.hpp>

#include <memory>

namespace nv::glass_qt {

[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_glass_component();
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_glass_component();

[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_glass_component() {
  return {make_widget_glass_component(), make_quick_glass_component()};
}

}  // namespace nv::glass_qt
