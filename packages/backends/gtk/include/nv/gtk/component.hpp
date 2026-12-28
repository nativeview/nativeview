// GTK4 backend component contracts (`PaintComponent` + `NativeViewComponent`), zero module deps.
#pragma once

#include <cairo.h>
#include <gtk/gtk.h>

#include <nv/host/component_registry.hpp>

namespace nv::gtk {

/// Maps any `NV_ARIA_ROLE_*` constant to its GTK 4 `GtkAccessibleRole`.
[[nodiscard]] GtkAccessibleRole aria_role_to_gtk(uint8_t role) noexcept;

/// Shared zero-size GTK4 `GtkWidgetClass::measure` / `GtkCustomLayout` measure callback: NV's
/// layout engine computes every box's exact size via `gtk_widget_set_size_request`.
inline void zero_measure(GtkWidget*, GtkOrientation, int, int* minimum, int* natural,
                         int* minimum_baseline, int* natural_baseline) noexcept {
  if (minimum != nullptr) *minimum = 0;
  if (natural != nullptr) *natural = 0;
  if (minimum_baseline != nullptr) *minimum_baseline = -1;
  if (natural_baseline != nullptr) *natural_baseline = -1;
}

/// Disconnects `destroy_handler`, clears the draw callback, and releases a ref-sunk `GtkDrawingArea`.
inline void dispose_drawing_area(GtkWidget*& area, gulong& destroy_handler) noexcept {
  if (area == nullptr) return;
  if (destroy_handler != 0u) {
    g_signal_handler_disconnect(area, destroy_handler);
    destroy_handler = 0u;
  }
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area), nullptr, nullptr, nullptr);
  g_object_unref(area);
  area = nullptr;
}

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
