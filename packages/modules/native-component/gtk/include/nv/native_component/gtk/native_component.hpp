// GTK4 `nv.native_component` leaf: register a `GtkWidget` factory per React Native component name.
//
//   nv::native_component_gtk::registry().add("RCTSwitch", std::make_shared<MySwitchFactory>());
//   host.register_component(nv::native_component_gtk::make_native_component());
//
// The host parents, places and frees the returned widgets; unknown names show a placeholder label.
#pragma once

#include "NvGtkHost.hpp"

#include <nv/native_component/native_component.hpp>

#include <gtk/gtk.h>

#include <memory>

namespace nv::native_component_gtk {

/// Factory of one component name (`create(root_widget, props, emit)` returns a floating widget).
using Factory = nv::native_component::Factory<GtkWidget*>;

/// The process-wide GTK factory registry.
[[nodiscard]] inline nv::native_component::Registry<GtkWidget*>& registry() {
  return nv::native_component::registry<GtkWidget*>();
}

/// Creates the `nv.native_component` GTK4 `NativeViewComponent` over `registry()`.
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_native_component();

}  // namespace nv::native_component_gtk
