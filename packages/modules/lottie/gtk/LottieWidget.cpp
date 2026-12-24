#include <nv/lottie/gtk/lottie_widget.hpp>

#include <utility>

namespace nv::lottie_gtk {

bool paint_lottie_cairo(cairo_t* cr, const lottie_cxx::LottiePlayer& player,
                        float x, float y, float width, float height) noexcept {
  if (cr == nullptr || width <= 0.0f || height <= 0.0f || !player.valid()) return false;
  const auto cmds = player.commands();
  if (cmds.empty()) return false;

  cairo_save(cr);
  cairo_translate(cr, x, y);
  cairo_rectangle(cr, 0.0, 0.0, width, height);
  cairo_clip(cr);

  const auto xf = player.fit_transform(width, height);
  cairo_matrix_t mat{xf.a, xf.b, xf.c, xf.d, xf.tx, xf.ty};
  cairo_transform(cr, &mat);

  for (const auto& cmd : cmds) {
    const auto pcmds = player.path_cmds_for(cmd);
    if (pcmds.empty()) continue;
    cairo_new_path(cr);
    for (const auto& pc : pcmds) {
      switch (pc.kind) {
        case lottie_cxx::PathCmdKind::MoveTo:
          cairo_move_to(cr, pc.x1, pc.y1);
          break;
        case lottie_cxx::PathCmdKind::LineTo:
          cairo_line_to(cr, pc.x1, pc.y1);
          break;
        case lottie_cxx::PathCmdKind::CubicTo:
          cairo_curve_to(cr, pc.x1, pc.y1, pc.x2, pc.y2, pc.x3, pc.y3);
          break;
        case lottie_cxx::PathCmdKind::Close:
          cairo_close_path(cr);
          break;
      }
    }
    cairo_set_source_rgba(cr, static_cast<double>(cmd.r) / 255.0,
                          static_cast<double>(cmd.g) / 255.0, static_cast<double>(cmd.b) / 255.0,
                          static_cast<double>(cmd.a) / 255.0);
    if (!cmd.is_stroke) {
      cairo_set_fill_rule(cr, cmd.even_odd ? CAIRO_FILL_RULE_EVEN_ODD : CAIRO_FILL_RULE_WINDING);
      cairo_fill(cr);
    } else {
      cairo_set_line_width(cr, cmd.stroke_width);
      cairo_line_cap_t cap = CAIRO_LINE_CAP_ROUND;
      if (cmd.cap == 0u) cap = CAIRO_LINE_CAP_BUTT;
      else if (cmd.cap == 2u) cap = CAIRO_LINE_CAP_SQUARE;
      cairo_set_line_cap(cr, cap);
      cairo_line_join_t join = CAIRO_LINE_JOIN_ROUND;
      if (cmd.join == 0u) join = CAIRO_LINE_JOIN_MITER;
      else if (cmd.join == 2u) join = CAIRO_LINE_JOIN_BEVEL;
      cairo_set_line_join(cr, join);
      cairo_set_miter_limit(cr, cmd.miter_limit);
      cairo_stroke(cr);
    }
  }

  cairo_restore(cr);
  return true;
}

LottieWidget::LottieWidget() {
  area_ = gtk_drawing_area_new();
  g_object_ref_sink(area_);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), &LottieWidget::on_draw, this, nullptr);
  destroy_handler_ =
      g_signal_connect(area_, "destroy", G_CALLBACK(&LottieWidget::on_destroy), this);
}

LottieWidget::~LottieWidget() {
  if (area_ != nullptr) {
    stop_tick();
    if (destroy_handler_ != 0u) {
      g_signal_handler_disconnect(area_, destroy_handler_);
      destroy_handler_ = 0u;
    }
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), nullptr, nullptr, nullptr);
    g_object_unref(area_);
    area_ = nullptr;
  }
}

bool LottieWidget::set_asset(std::span<const uint8_t> bytes) {
  const bool ok = player_.set_asset(bytes);
  sync_tick();
  return ok;
}

void LottieWidget::set_props(const lottie_cxx::LottieProps& props) {
  player_.set_props(props);
  sync_tick();
}

void LottieWidget::set_on_complete(lottie_cxx::LottiePlayer::CompleteCallback cb) {
  player_.set_on_complete(std::move(cb));
}

void LottieWidget::sync_tick() noexcept {
  if (area_ == nullptr) return;
  if (player_.is_active()) {
    if (tick_id_ == 0u) {
      tick_id_ = gtk_widget_add_tick_callback(area_, &LottieWidget::on_tick, this, nullptr);
    }
  } else {
    stop_tick();
  }
  gtk_widget_queue_draw(area_);
}

void LottieWidget::stop_tick() noexcept {
  if (area_ != nullptr && tick_id_ != 0u) {
    gtk_widget_remove_tick_callback(area_, tick_id_);
    tick_id_ = 0u;
  }
}

void LottieWidget::on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  auto* self = static_cast<LottieWidget*>(data);
  if (self == nullptr || !self->player_.valid()) return;
  self->player_.step_now();
  (void)paint_lottie_cairo(cr, self->player_, 0.0f, 0.0f, static_cast<float>(width),
                           static_cast<float>(height));
  if (!self->player_.is_active()) self->stop_tick();
}

gboolean LottieWidget::on_tick(GtkWidget* widget, GdkFrameClock*, gpointer data) {
  auto* self = static_cast<LottieWidget*>(data);
  if (self == nullptr || !self->player_.is_active()) {
    if (self != nullptr) self->tick_id_ = 0u;
    return G_SOURCE_REMOVE;
  }
  gtk_widget_queue_draw(widget);
  return G_SOURCE_CONTINUE;
}

void LottieWidget::on_destroy(GtkWidget*, gpointer data) {
  auto* self = static_cast<LottieWidget*>(data);
  if (self == nullptr) return;
  self->tick_id_ = 0u;
  self->destroy_handler_ = 0u;
  self->area_ = nullptr;
}

}  // namespace nv::lottie_gtk
