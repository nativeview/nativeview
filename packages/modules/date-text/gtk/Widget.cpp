#include <nv/date_text/gtk/paint_component.hpp>
#include <nv/date_text/gtk/widget.hpp>

namespace nv::date_text_gtk {

DateTextWidget::DateTextWidget() {
  area_ = gtk_drawing_area_new();
  g_object_ref_sink(area_);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), &DateTextWidget::on_draw, this, nullptr);
  destroy_handler_ =
      g_signal_connect(area_, "destroy", G_CALLBACK(&DateTextWidget::on_destroy), this);
}

DateTextWidget::~DateTextWidget() {
  stop_timer();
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

void DateTextWidget::set_entry(const date_text::DateTextEntry& entry) {
  if (entry_ == entry) return;
  entry_ = entry;
  sync_timer();
  if (area_ != nullptr) gtk_widget_queue_draw(area_);
}

void DateTextWidget::set_fixed_now_epoch_s(std::optional<int64_t> epoch_s) {
  if (fixed_now_epoch_s_ == epoch_s) return;
  fixed_now_epoch_s_ = epoch_s;
  sync_timer();
  if (area_ != nullptr) gtk_widget_queue_draw(area_);
}

void DateTextWidget::sync_timer() {
  const bool should_tick = area_ != nullptr && !fixed_now_epoch_s_.has_value() && entry_.is_time_varying();
  if (should_tick) {
    if (tick_source_ == 0u) {
      tick_source_ = g_timeout_add_seconds(1u, &DateTextWidget::on_tick, this);
    }
  } else {
    stop_timer();
  }
}

void DateTextWidget::stop_timer() noexcept {
  if (tick_source_ != 0u) {
    g_source_remove(tick_source_);
    tick_source_ = 0u;
  }
}

void DateTextWidget::on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  auto* self = static_cast<DateTextWidget*>(data);
  if (self == nullptr) return;
  const int64_t now_s = self->fixed_now_epoch_s_.value_or(host::current_epoch_seconds());
  (void)render_date_text_to_cairo(cr, static_cast<double>(width), static_cast<double>(height), self->entry_, now_s);
}

gboolean DateTextWidget::on_tick(gpointer data) {
  auto* self = static_cast<DateTextWidget*>(data);
  if (self == nullptr || self->area_ == nullptr || self->fixed_now_epoch_s_.has_value() ||
      !self->entry_.is_time_varying()) {
    if (self != nullptr) self->tick_source_ = 0u;
    return G_SOURCE_REMOVE;
  }
  gtk_widget_queue_draw(self->area_);
  return G_SOURCE_CONTINUE;
}

void DateTextWidget::on_destroy(GtkWidget*, gpointer data) {
  auto* self = static_cast<DateTextWidget*>(data);
  if (self == nullptr) return;
  self->stop_timer();
  self->destroy_handler_ = 0u;
  self->area_ = nullptr;
}

}  // namespace nv::date_text_gtk
