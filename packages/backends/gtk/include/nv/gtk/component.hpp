// GTK4 backend component contracts (`PaintComponent` + `NativeViewComponent`), zero module deps.
#pragma once

#include <cairo.h>
#include <gtk/gtk.h>

#include <nv/host/component_registry.hpp>

namespace nv::gtk {

/// Maps any `NV_ARIA_ROLE_*` constant to its GTK 4 `GtkAccessibleRole`.
[[nodiscard]] GtkAccessibleRole aria_role_to_gtk(uint8_t role) noexcept;

/// Cairo paint target handed to `GtkPaintComponent::paint` inside `GtkWidgetClass::snapshot`.
struct GtkPaintContext {
  cairo_t* cr = nullptr;
};

using GtkPaintComponent = host::PaintComponent<GtkPaintContext>;

class NvGtkHost;

/// Context handed to `GtkNativeViewComponent` batch lifecycle methods.
struct GtkNativeSyncContext {
  GtkWidget* root_widget = nullptr;
  NvGtkHost* host = nullptr;
};

using GtkNativeViewComponent = host::NativeViewComponent<GtkWidget*, GtkNativeSyncContext>;
using GtkComponentRegistry = host::ComponentRegistry<GtkPaintContext, GtkWidget*, GtkNativeSyncContext>;

}  // namespace nv::gtk
