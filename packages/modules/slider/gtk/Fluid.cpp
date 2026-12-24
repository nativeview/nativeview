// Cairo fluid capsule renderer + `GtkGestureDrag` / keyboard / scroll interaction for GTK4 `nv.slider`.
#include "Fluid.hpp"

#include <algorithm>
#include <cmath>

namespace nv::slider_gtk {

namespace {

constexpr double kPi = 3.14159265358979323846;

void cairo_set_rgba(cairo_t* cr, nv::host::Rgba c) noexcept {
  cairo_set_source_rgba(cr, c.r() / 255.0, c.g() / 255.0, c.b() / 255.0, c.a() / 255.0);
}

void cairo_rounded_rect(cairo_t* cr, double x, double y, double w, double h, double radius) noexcept {
  if (w <= 0.0 || h <= 0.0) return;
  const double r = std::clamp(radius, 0.0, std::min(w, h) * 0.5);
  cairo_new_sub_path(cr);
  cairo_arc(cr, x + w - r, y + r, r, -0.5 * kPi, 0.0);
  cairo_arc(cr, x + w - r, y + h - r, r, 0.0, 0.5 * kPi);
  cairo_arc(cr, x + r, y + h - r, r, 0.5 * kPi, kPi);
  cairo_arc(cr, x + r, y + r, r, kPi, 1.5 * kPi);
  cairo_close_path(cr);
}

void fluid_draw_func(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  auto* f = static_cast<FluidState*>(data);
  if (f == nullptr || f->entry == nullptr || f->cb.get_state == nullptr) return;
  const nv::slider::SliderResolvedState* st = f->cb.get_state(f->entry);
  if (st == nullptr || st->defer_to_children() || width <= 0 || height <= 0) return;

  const nv::slider::SliderEntry paint_entry = st->to_paint_entry();
  const auto geom = nv::slider::compute_slider_geometry(paint_entry, static_cast<float>(width),
                                                        static_cast<float>(height), f->active_t, f->stretch_px);
  if (!geom) return;

  if (geom->draw_inactive) {
    cairo_set_rgba(cr, geom->track_color);
    cairo_rounded_rect(cr, geom->inactive_x, geom->inactive_y, geom->inactive_w, geom->inactive_h, geom->rail_radius);
    cairo_fill(cr);
  }
  if (geom->draw_fill) {
    cairo_save(cr);
    cairo_rounded_rect(cr, geom->track_x, geom->track_y, geom->track_w, geom->track_h, geom->rail_radius);
    cairo_clip(cr);
    cairo_set_rgba(cr, geom->fill_color);
    cairo_rectangle(cr, geom->fill_x, geom->fill_y, geom->fill_w, geom->fill_h);
    cairo_fill(cr);
    cairo_restore(cr);
  }
  if (paint_entry.tick_count >= 2u && geom->tick_radius > 0.0f) {
    cairo_set_rgba(cr, geom->tick_color);
    const uint16_t count = std::min(paint_entry.tick_count, nv::slider::policy_max_rendered_ticks());
    for (uint16_t i = 0u; i < count; ++i) {
      const auto [tx, ty] = nv::slider::slider_tick_center(paint_entry, *geom, i, count);
      cairo_new_sub_path(cr);
      cairo_arc(cr, tx, ty, geom->tick_radius, 0.0, 2.0 * kPi);
      cairo_fill(cr);
    }
  }
}

void apply_fluid_point(FluidState* f, double local_x, double local_y) {
  if (f == nullptr || f->entry == nullptr || f->cb.get_state == nullptr || f->cb.get_widget == nullptr) return;
  const nv::slider::SliderResolvedState* st = f->cb.get_state(f->entry);
  GtkWidget* w = f->cb.get_widget(f->entry);
  if (st == nullptr || w == nullptr || st->effective_disabled() || st->has_degenerate_range()) return;

  const int width = gtk_widget_get_width(w);
  const int height = gtk_widget_get_height(w);
  const auto sample = nv::slider::sample_fluid_pointer(*st, static_cast<float>(local_x), static_cast<float>(local_y),
                                                       static_cast<float>(width), static_cast<float>(height));
  if (f->cb.emit_change != nullptr && !f->cb.emit_change(f->entry, sample.value)) return;
  if (std::fabs(sample.stretch_px - f->stretch_px) > 1e-3f) {
    f->stretch_px = sample.stretch_px;
    if (f->cb.emit_stretch != nullptr && !f->cb.emit_stretch(f->entry, f->stretch_px)) return;
    if (GtkWidget* cur = f->cb.get_widget(f->entry); cur != nullptr) gtk_widget_queue_draw(cur);
  }
}

void on_drag_begin(GtkGestureDrag*, gdouble start_x, gdouble start_y, gpointer data) {
  auto* f = static_cast<FluidState*>(data);
  if (f == nullptr || f->entry == nullptr || f->cb.get_state == nullptr) return;
  const nv::slider::SliderResolvedState* st = f->cb.get_state(f->entry);
  if (st == nullptr || st->effective_disabled() || st->has_degenerate_range()) return;
  if (GtkWidget* w = f->cb.get_widget(f->entry); w != nullptr) (void)gtk_widget_grab_focus(w);
  f->drag_start_x = start_x;
  f->drag_start_y = start_y;
  f->dragging = true;
  f->active_t = 1.0f;
  if (GtkWidget* w = f->cb.get_widget(f->entry); w != nullptr) gtk_widget_queue_draw(w);
  apply_fluid_point(f, start_x, start_y);
}

void on_drag_update(GtkGestureDrag*, gdouble offset_x, gdouble offset_y, gpointer data) {
  auto* f = static_cast<FluidState*>(data);
  if (f == nullptr || !f->dragging) return;
  apply_fluid_point(f, f->drag_start_x + offset_x, f->drag_start_y + offset_y);
}

void on_drag_end(GtkGestureDrag*, gdouble, gdouble, gpointer data) {
  auto* f = static_cast<FluidState*>(data);
  if (f == nullptr || !f->dragging) return;
  f->dragging = false;
  f->active_t = 0.0f;
  if (std::fabs(f->stretch_px) > 1e-3f) {
    f->stretch_px = 0.0f;
    if (f->cb.emit_stretch != nullptr && !f->cb.emit_stretch(f->entry, 0.0f)) return;
  }
  if (f->cb.emit_commit != nullptr && !f->cb.emit_commit(f->entry)) return;
  if (f->cb.get_widget != nullptr) {
    if (GtkWidget* w = f->cb.get_widget(f->entry); w != nullptr) gtk_widget_queue_draw(w);
  }
}

void on_drag_cancel(GtkGesture*, GdkEventSequence*, gpointer data) {
  auto* f = static_cast<FluidState*>(data);
  if (f == nullptr) return;
  (void)cancel_fluid_drag(*f);
}

gboolean on_key_pressed(GtkEventControllerKey*, guint keyval, guint, GdkModifierType, gpointer data) {
  auto* f = static_cast<FluidState*>(data);
  if (f == nullptr || f->entry == nullptr || f->cb.get_state == nullptr) return FALSE;
  const nv::slider::SliderResolvedState* st = f->cb.get_state(f->entry);
  if (st == nullptr || st->effective_disabled() || st->has_degenerate_range()) return FALSE;

  const auto [lo, hi] = st->normalized_bounds();
  const float span = hi - lo;
  const float eff_step = st->effective_step();
  const float single = (std::isfinite(eff_step) && eff_step > 0.0f) ? eff_step : (span * 0.01f);
  const float page = std::max(single * 10.0f, span * 0.1f);
  const float cur = st->quantized_value();
  const float sign = (!st->vertical && st->rtl) ? -1.0f : 1.0f;

  float target = cur;
  switch (keyval) {
    case GDK_KEY_Left: target = cur - sign * single; break;
    case GDK_KEY_Right: target = cur + sign * single; break;
    case GDK_KEY_Down: target = cur - single; break;
    case GDK_KEY_Up: target = cur + single; break;
    case GDK_KEY_Page_Down: target = cur - page; break;
    case GDK_KEY_Page_Up: target = cur + page; break;
    case GDK_KEY_Home: target = lo; break;
    case GDK_KEY_End: target = hi; break;
    default: return FALSE;
  }
  if (f->cb.emit_change != nullptr) (void)f->cb.emit_change(f->entry, st->quantize(target));
  return TRUE;
}

void on_key_released(GtkEventControllerKey*, guint keyval, guint, GdkModifierType, gpointer data) {
  auto* f = static_cast<FluidState*>(data);
  if (f == nullptr || f->cb.emit_commit == nullptr) return;
  switch (keyval) {
    case GDK_KEY_Left:
    case GDK_KEY_Right:
    case GDK_KEY_Up:
    case GDK_KEY_Down:
    case GDK_KEY_Home:
    case GDK_KEY_End:
    case GDK_KEY_Page_Up:
    case GDK_KEY_Page_Down: (void)f->cb.emit_commit(f->entry); break;
    default: break;
  }
}

gboolean on_scroll(GtkEventControllerScroll*, gdouble dx, gdouble dy, gpointer data) {
  auto* f = static_cast<FluidState*>(data);
  if (f == nullptr || f->entry == nullptr || f->cb.get_state == nullptr) return FALSE;
  const nv::slider::SliderResolvedState* st = f->cb.get_state(f->entry);
  if (st == nullptr || st->effective_disabled() || st->has_degenerate_range()) return FALSE;
  const double delta = (dy != 0.0) ? -dy : dx;
  if (delta == 0.0) return FALSE;
  const auto [lo, hi] = st->normalized_bounds();
  const float eff_step = st->effective_step();
  const float step = (std::isfinite(eff_step) && eff_step > 0.0f) ? eff_step : ((hi - lo) * 0.01f);
  const float qv = st->quantize(st->quantized_value() + (delta > 0.0 ? step : -step));
  if (f->cb.emit_change != nullptr && !f->cb.emit_change(f->entry, qv)) return TRUE;
  if (f->cb.emit_commit != nullptr) (void)f->cb.emit_commit(f->entry);
  return TRUE;
}

}  // namespace

void attach_fluid_drawing_area(GtkWidget* widget, FluidState& fluid, void* entry, FluidCallbacks cb) {
  fluid.entry = entry;
  fluid.cb = cb;
  gtk_widget_set_focusable(widget, TRUE);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(widget), &fluid_draw_func, &fluid, nullptr);

  GtkGesture* drag = gtk_gesture_drag_new();
  gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(drag), GDK_BUTTON_PRIMARY);
  fluid.drag_gesture = drag;
  fluid.drag_begin_handler = g_signal_connect(drag, "drag-begin", host::to_gcallback(&on_drag_begin), &fluid);
  fluid.drag_update_handler = g_signal_connect(drag, "drag-update", host::to_gcallback(&on_drag_update), &fluid);
  fluid.drag_end_handler = g_signal_connect(drag, "drag-end", host::to_gcallback(&on_drag_end), &fluid);
  fluid.drag_cancel_handler = g_signal_connect(drag, "cancel", host::to_gcallback(&on_drag_cancel), &fluid);
  gtk_widget_add_controller(widget, GTK_EVENT_CONTROLLER(drag));

  GtkEventController* key = gtk_event_controller_key_new();
  fluid.key_ctrl = key;
  fluid.key_pressed_handler = g_signal_connect(key, "key-pressed", host::to_gcallback(&on_key_pressed), &fluid);
  fluid.key_released_handler = g_signal_connect(key, "key-released", host::to_gcallback(&on_key_released), &fluid);
  gtk_widget_add_controller(widget, key);

  GtkEventController* scroll = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_BOTH_AXES);
  fluid.scroll_ctrl = scroll;
  fluid.scroll_handler = g_signal_connect(scroll, "scroll", host::to_gcallback(&on_scroll), &fluid);
  gtk_widget_add_controller(widget, scroll);
}

void detach_fluid_drawing_area(GtkWidget* widget, FluidState& fluid) noexcept {
  if (widget != nullptr && GTK_IS_DRAWING_AREA(widget)) {
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(widget), nullptr, nullptr, nullptr);
  }
  if (fluid.drag_gesture != nullptr) {
    if (fluid.drag_begin_handler != 0u) g_signal_handler_disconnect(fluid.drag_gesture, fluid.drag_begin_handler);
    if (fluid.drag_update_handler != 0u) g_signal_handler_disconnect(fluid.drag_gesture, fluid.drag_update_handler);
    if (fluid.drag_end_handler != 0u) g_signal_handler_disconnect(fluid.drag_gesture, fluid.drag_end_handler);
    if (fluid.drag_cancel_handler != 0u) g_signal_handler_disconnect(fluid.drag_gesture, fluid.drag_cancel_handler);
  }
  if (fluid.key_ctrl != nullptr) {
    if (fluid.key_pressed_handler != 0u) g_signal_handler_disconnect(fluid.key_ctrl, fluid.key_pressed_handler);
    if (fluid.key_released_handler != 0u) g_signal_handler_disconnect(fluid.key_ctrl, fluid.key_released_handler);
  }
  if (fluid.scroll_ctrl != nullptr && fluid.scroll_handler != 0u) {
    g_signal_handler_disconnect(fluid.scroll_ctrl, fluid.scroll_handler);
  }
  fluid = FluidState{};
}

bool cancel_fluid_drag(FluidState& fluid) {
  const bool was_active = fluid.dragging || fluid.active_t != 0.0f;
  const bool had_stretch = std::fabs(fluid.stretch_px) > 1e-3f;
  fluid.dragging = false;
  fluid.active_t = 0.0f;
  fluid.stretch_px = 0.0f;
  if (fluid.cb.clear_dirty != nullptr) fluid.cb.clear_dirty(fluid.entry);
  if (had_stretch && fluid.cb.emit_stretch != nullptr) {
    if (!fluid.cb.emit_stretch(fluid.entry, 0.0f)) return false;
  }
  if ((was_active || had_stretch) && fluid.cb.get_widget != nullptr) {
    if (GtkWidget* w = fluid.cb.get_widget(fluid.entry); w != nullptr) gtk_widget_queue_draw(w);
  }
  return true;
}

void sync_fluid_a11y_and_redraw(GtkWidget* widget, const nv::slider::SliderResolvedState& state) noexcept {
  if (widget == nullptr || !GTK_IS_DRAWING_AREA(widget)) return;
  const GtkTextDirection want_dir = state.rtl ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR;
  if (gtk_widget_get_direction(widget) != want_dir) gtk_widget_set_direction(widget, want_dir);
  const auto [lo, hi] = state.normalized_bounds();
  const double qv = static_cast<double>(state.quantized_value());
  gtk_accessible_update_property(
      GTK_ACCESSIBLE(widget), GTK_ACCESSIBLE_PROPERTY_VALUE_MIN, static_cast<double>(lo),
      GTK_ACCESSIBLE_PROPERTY_VALUE_MAX, static_cast<double>(hi), GTK_ACCESSIBLE_PROPERTY_VALUE_NOW, qv,
      GTK_ACCESSIBLE_PROPERTY_ORIENTATION, state.vertical ? GTK_ORIENTATION_VERTICAL : GTK_ORIENTATION_HORIZONTAL, -1);
  gtk_widget_queue_draw(widget);
}

}  // namespace nv::slider_gtk
