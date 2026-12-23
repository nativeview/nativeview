// Standalone GTK4 `GaugeWidget` backed by `nv::gauge_gtk::render_gauge_to_cairo` (zero `NvGtkHost` required).
#pragma once

#include <gtk/gtk.h>
#include <nv/gauge/paint_state.hpp>

namespace nv::gauge_gtk {

/// Standalone GTK4 widget rendering a circular or linear gauge via `GtkDrawingArea` + Cairo/Pango.
class GaugeWidget {
 public:
  GaugeWidget();
  ~GaugeWidget();

  GaugeWidget(const GaugeWidget&) = delete;
  GaugeWidget& operator=(const GaugeWidget&) = delete;

  /// Underlying `GtkWidget*` (`GtkDrawingArea`) to pack into any GTK4 container.
  [[nodiscard]] GtkWidget* widget() const noexcept { return area_; }

  /// Updates all gauge properties and queues a redraw if changed.
  void set_entry(const gauge::GaugeEntry& entry);

  /// Updates the current reading and queues a redraw if changed.
  void set_value(float value);

  /// Returns the current gauge entry.
  [[nodiscard]] const gauge::GaugeEntry& entry() const noexcept { return entry_; }

 private:
  static void on_draw(GtkDrawingArea* area, cairo_t* cr, int width, int height, gpointer data);
  static void on_destroy(GtkWidget* widget, gpointer data);

  GtkWidget* area_ = nullptr;
  gulong destroy_handler_ = 0u;
  gauge::GaugeEntry entry_{};
};

}  // namespace nv::gauge_gtk
