#include <nv/gauge/gtk/paint_component.hpp>
#include <nv/gauge/gtk/widget.hpp>

#include <bit>

namespace nv::gauge_gtk {

GaugeWidget::GaugeWidget() {
  area_ = gtk_drawing_area_new();
  g_object_ref_sink(area_);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), &GaugeWidget::on_draw, this, nullptr);
  destroy_handler_ =
      g_signal_connect(area_, "destroy", G_CALLBACK(&GaugeWidget::on_destroy), this);
}

GaugeWidget::~GaugeWidget() {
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

void GaugeWidget::set_entry(const gauge::GaugeEntry& entry) {
  if (entry_ == entry) return;
  entry_ = entry;
  if (area_ != nullptr) gtk_widget_queue_draw(area_);
}

void GaugeWidget::set_value(float value) {
  if (std::bit_cast<uint32_t>(entry_.value) == std::bit_cast<uint32_t>(value)) return;
  entry_.value = value;
  if (area_ != nullptr) gtk_widget_queue_draw(area_);
}

void GaugeWidget::on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  auto* self = static_cast<GaugeWidget*>(data);
  if (self == nullptr) return;
  (void)render_gauge_to_cairo(cr, static_cast<double>(width), static_cast<double>(height), self->entry_);
}

void GaugeWidget::on_destroy(GtkWidget*, gpointer data) {
  auto* self = static_cast<GaugeWidget*>(data);
  if (self == nullptr) return;
  self->destroy_handler_ = 0u;
  self->area_ = nullptr;
}

}  // namespace nv::gauge_gtk
