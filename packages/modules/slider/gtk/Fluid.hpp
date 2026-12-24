// Internal fluid-slider helper for `nv.slider` GTK4 (`GtkDrawingArea` + `GtkGestureDrag`).
#pragma once

#include <nv/gtk_component_helpers.hpp>
#include <nv/slider/state.hpp>

#include <atomic>
#include <cstdint>
#include <memory>

namespace nv::slider_gtk {

struct FluidCallbacks {
  bool (*emit_change)(void* entry, float qv) = nullptr;
  bool (*emit_commit)(void* entry) = nullptr;
  bool (*emit_stretch)(void* entry, float stretch_px) = nullptr;
  void (*clear_dirty)(void* entry) = nullptr;
  const nv::slider::SliderResolvedState* (*get_state)(const void* entry) = nullptr;
  GtkWidget* (*get_widget)(const void* entry) = nullptr;
};

struct FluidState {
  GtkGesture* drag_gesture = nullptr;
  GtkEventController* key_ctrl = nullptr;
  GtkEventController* scroll_ctrl = nullptr;
  gulong drag_begin_handler = 0u;
  gulong drag_update_handler = 0u;
  gulong drag_end_handler = 0u;
  gulong drag_cancel_handler = 0u;
  gulong key_pressed_handler = 0u;
  gulong key_released_handler = 0u;
  gulong scroll_handler = 0u;
  double drag_start_x = 0.0;
  double drag_start_y = 0.0;
  float active_t = 0.0f;
  float stretch_px = 0.0f;
  bool dragging = false;
  void* entry = nullptr;
  FluidCallbacks cb{};
};

void attach_fluid_drawing_area(GtkWidget* widget, FluidState& fluid, void* entry, FluidCallbacks cb);
void detach_fluid_drawing_area(GtkWidget* widget, FluidState& fluid) noexcept;
[[nodiscard]] bool cancel_fluid_drag(FluidState& fluid);
void sync_fluid_a11y_and_redraw(GtkWidget* widget, const nv::slider::SliderResolvedState& state) noexcept;

}  // namespace nv::slider_gtk
