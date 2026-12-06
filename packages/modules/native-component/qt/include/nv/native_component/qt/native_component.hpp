// Qt 6 `nv.native_component` leaf: register a `QWidget` (Widgets host) and/or `QQuickItem`
// (Quick host) factory per React Native component name.
//
//   nv::native_component_qt::widget_registry().add("RCTSwitch", std::make_shared<MySwitchFactory>());
//   host.register_component(nv::native_component_qt::make_native_component());
//
// The host parents, places and frees the returned views; unknown names show a placeholder.
#pragma once

#include "NvQtHost.hpp"

#include <nv/native_component/native_component.hpp>

#include <memory>

class QQuickItem;
class QWidget;

namespace nv::native_component_qt {

using WidgetFactory = nv::native_component::Factory<QWidget*>;
using QuickFactory = nv::native_component::Factory<QQuickItem*>;

[[nodiscard]] inline nv::native_component::Registry<QWidget*>& widget_registry() {
  return nv::native_component::registry<QWidget*>();
}
[[nodiscard]] inline nv::native_component::Registry<QQuickItem*>& quick_registry() {
  return nv::native_component::registry<QQuickItem*>();
}

[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_native_component();
/// `nullptr` when Qt Quick is not built.
[[nodiscard]] std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_native_component();

/// Auto-catalog factory: both Qt Widgets and Qt Quick plugins for `QtHost::register_component`.
[[nodiscard]] inline nv::qt::QtNativeComponentBundle make_native_component() {
  return {make_widget_native_component(), make_quick_native_component()};
}

}  // namespace nv::native_component_qt
