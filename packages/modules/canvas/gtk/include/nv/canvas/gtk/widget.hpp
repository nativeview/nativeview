// Standalone GTK4 `CanvasWidget` backed by `nv::canvas_gtk::render_draw_list_to_cairo` (zero `NvGtkHost` required).
#pragma once

#include <gtk/gtk.h>
#include <nv/canvas/draw_list.hpp>

#include <cstdint>
#include <span>
#include <vector>

namespace nv::canvas_gtk {

/// Standalone GTK4 widget rendering flat `nv.res.draw_list` bytes via `GtkDrawingArea` + Cairo.
class CanvasWidget {
 public:
  CanvasWidget();
  ~CanvasWidget();

  CanvasWidget(const CanvasWidget&) = delete;
  CanvasWidget& operator=(const CanvasWidget&) = delete;

  /// Underlying `GtkWidget*` (`GtkDrawingArea`) to pack into any GTK4 container.
  [[nodiscard]] GtkWidget* widget() const noexcept { return area_; }

  /// Validates and replaces the `nv.res.draw_list` byte payload and queues a redraw.
  [[nodiscard]] canvas::DrawListDecodeResult set_draw_list(std::span<const uint8_t> bytes);

  /// Clears the currently attached draw list.
  void clear();

  /// Returns the currently stored validated draw-list bytes.
  [[nodiscard]] std::span<const uint8_t> draw_list() const noexcept { return bytes_; }

 private:
  static void on_draw(GtkDrawingArea* area, cairo_t* cr, int width, int height, gpointer data);
  static void on_destroy(GtkWidget* widget, gpointer data);

  GtkWidget* area_ = nullptr;
  gulong destroy_handler_ = 0u;
  std::vector<uint8_t> bytes_;
};

}  // namespace nv::canvas_gtk
