#include <nv/canvas/gtk/paint_component.hpp>
#include <nv/canvas/gtk/widget.hpp>

namespace nv::canvas_gtk {

CanvasWidget::CanvasWidget() {
  area_ = gtk_drawing_area_new();
  g_object_ref_sink(area_);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), &CanvasWidget::on_draw, this, nullptr);
  destroy_handler_ =
      g_signal_connect(area_, "destroy", G_CALLBACK(&CanvasWidget::on_destroy), this);
}

CanvasWidget::~CanvasWidget() {
  if (area_ != nullptr) {
    if (destroy_handler_ != 0u) {
      g_signal_handler_disconnect(area_, destroy_handler_);
      destroy_handler_ = 0u;
    }
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), nullptr, nullptr, nullptr);
    g_object_unref(area_);
    area_ = nullptr;
  }
}

canvas::DrawListDecodeResult CanvasWidget::set_draw_list(std::span<const uint8_t> bytes) {
  if (bytes.empty()) {
    clear();
    return canvas::DrawListDecodeResult{canvas::DrawListError::Ok, 0u, 0u};
  }
  const auto check = canvas::validate_draw_list(bytes);
  if (!check.ok()) return check;
  bytes_.assign(bytes.begin(), bytes.end());
  if (area_ != nullptr) gtk_widget_queue_draw(area_);
  return check;
}

void CanvasWidget::clear() {
  if (bytes_.empty()) return;
  bytes_.clear();
  if (area_ != nullptr) gtk_widget_queue_draw(area_);
}

void CanvasWidget::on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  auto* self = static_cast<CanvasWidget*>(data);
  if (self == nullptr || self->bytes_.empty()) return;
  (void)render_draw_list_to_cairo(cr, static_cast<double>(width), static_cast<double>(height), self->bytes_);
}

void CanvasWidget::on_destroy(GtkWidget*, gpointer data) {
  auto* self = static_cast<CanvasWidget*>(data);
  if (self == nullptr) return;
  self->destroy_handler_ = 0u;
  self->area_ = nullptr;
}

}  // namespace nv::canvas_gtk
