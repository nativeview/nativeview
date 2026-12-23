#include <nv/svg/gtk/svg_widget.hpp>

namespace nv::svg_gtk {

SvgWidget::SvgWidget() {
  area_ = gtk_drawing_area_new();
  g_object_ref_sink(area_);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), &SvgWidget::on_draw, this, nullptr);
  destroy_handler_ =
      g_signal_connect(area_, "destroy", G_CALLBACK(&SvgWidget::on_destroy), this);
}

SvgWidget::~SvgWidget() {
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

bool SvgWidget::set_picture(std::span<const uint8_t> bytes) {
  const bool ok = player_.set_picture(bytes);
  queue_draw();
  return ok;
}

void SvgWidget::set_props(const svg_cxx::SvgPictureProps& props) {
  player_.set_props(props);
  queue_draw();
}

void SvgWidget::set_tint(std::optional<uint32_t> tint) {
  player_.set_tint(tint);
  queue_draw();
}

void SvgWidget::set_mirror_horizontal(bool mirror) {
  player_.set_mirror_horizontal(mirror);
  queue_draw();
}

void SvgWidget::set_opacity(float opacity) {
  player_.set_opacity(opacity);
  queue_draw();
}

void SvgWidget::queue_draw() noexcept {
  if (area_ != nullptr) {
    gtk_widget_queue_draw(area_);
  }
}

void SvgWidget::on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  auto* self = static_cast<SvgWidget*>(data);
  if (self == nullptr || !self->player_.valid() || width <= 0 || height <= 0) return;
  const float opacity = self->player_.props().opacity;
  if (opacity <= 0.0f) return;
  if (opacity < 1.0f) {
    cairo_push_group(cr);
    (void)render_svg_to_cairo(cr, static_cast<double>(width), static_cast<double>(height),
                              self->player_.bytes(), self->player_.effective_tint(),
                              self->player_.props().mirror_horizontal);
    cairo_pop_group_to_source(cr);
    cairo_paint_with_alpha(cr, static_cast<double>(opacity));
  } else {
    (void)render_svg_to_cairo(cr, static_cast<double>(width), static_cast<double>(height),
                              self->player_.bytes(), self->player_.effective_tint(),
                              self->player_.props().mirror_horizontal);
  }
}

void SvgWidget::on_destroy(GtkWidget*, gpointer data) {
  auto* self = static_cast<SvgWidget*>(data);
  if (self != nullptr) {
    self->destroy_handler_ = 0u;
    self->area_ = nullptr;
  }
}

}  // namespace nv::svg_gtk
