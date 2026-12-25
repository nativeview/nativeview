#include <nv/lottie/gtk/lottie_widget.hpp>

#include <algorithm>
#include <cmath>
#include <utility>

namespace nv::lottie_gtk {

namespace {

cairo_pattern_t* make_cairo_gradient(const lottie_cxx::DrawCommand& cmd,
                                     std::span<const lottie_cxx::GradientStop> stops) noexcept {
  if (stops.empty()) return nullptr;
  cairo_pattern_t* pat = nullptr;
  if (cmd.radial) {
    const double r = std::max<double>(std::hypot(cmd.grad_ex - cmd.grad_sx, cmd.grad_ey - cmd.grad_sy), 1e-4);
    pat = cairo_pattern_create_radial(cmd.grad_fx, cmd.grad_fy, 0.0, cmd.grad_sx, cmd.grad_sy, r);
  } else {
    double ex = cmd.grad_ex, ey = cmd.grad_ey;
    if (std::hypot(ex - cmd.grad_sx, ey - cmd.grad_sy) <= 1e-4) ex = cmd.grad_sx + 1.0;
    pat = cairo_pattern_create_linear(cmd.grad_sx, cmd.grad_sy, ex, ey);
  }
  cairo_pattern_set_extend(pat, CAIRO_EXTEND_PAD);
  for (const auto& s : stops) {
    cairo_pattern_add_color_stop_rgba(pat, s.offset, s.r / 255.0, s.g / 255.0, s.b / 255.0, s.a / 255.0);
  }
  return pat;
}

}  // namespace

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

  bool inv_stack[NV_LOTTIE_MAX_MATTE_DEPTH]{};
  size_t matte_sp = 0u, groups = 0u;
  for (const auto& cmd : cmds) {
    using K = lottie_cxx::DrawPaintKind;
    if (cmd.paint_kind == K::BeginMatteLayer) {
      cairo_push_group(cr);
      ++groups;
      continue;
    }
    if (cmd.paint_kind == K::BeginMatteMask) {
      if (matte_sp < NV_LOTTIE_MAX_MATTE_DEPTH) inv_stack[matte_sp++] = cmd.matte_inverted;
      cairo_push_group(cr);
      ++groups;
      continue;
    }
    if (cmd.paint_kind == K::EndMatteLayer) {
      if (groups >= 2u && matte_sp > 0u) {
        const bool inv = inv_stack[--matte_sp];
        cairo_pattern_t* mask_pat = cairo_pop_group(cr);
        cairo_save(cr);
        cairo_set_operator(cr, inv ? CAIRO_OPERATOR_DEST_OUT : CAIRO_OPERATOR_DEST_IN);
        cairo_set_source(cr, mask_pat);
        cairo_paint(cr);
        cairo_restore(cr);
        cairo_pattern_destroy(mask_pat);
        cairo_pop_group_to_source(cr);
        cairo_paint(cr);
        groups -= 2u;
      }
      continue;
    }

    const auto pcmds = player.path_cmds_for(cmd);
    if (pcmds.empty()) continue;
    cairo_new_path(cr);
    for (const auto& pc : pcmds) {
      if (pc.kind == lottie_cxx::PathCmdKind::MoveTo) cairo_move_to(cr, pc.x1, pc.y1);
      else if (pc.kind == lottie_cxx::PathCmdKind::LineTo) cairo_line_to(cr, pc.x1, pc.y1);
      else if (pc.kind == lottie_cxx::PathCmdKind::CubicTo) cairo_curve_to(cr, pc.x1, pc.y1, pc.x2, pc.y2, pc.x3, pc.y3);
      else cairo_close_path(cr);
    }

    cairo_pattern_t* grad = nullptr;
    if (cmd.paint_kind == K::GradientFill || cmd.paint_kind == K::GradientStroke) {
      grad = make_cairo_gradient(cmd, player.gradient_stops_for(cmd));
      if (grad == nullptr) continue;
      cairo_set_source(cr, grad);
    } else {
      cairo_set_source_rgba(cr, cmd.r / 255.0, cmd.g / 255.0, cmd.b / 255.0, cmd.a / 255.0);
    }
    if (!cmd.is_stroke()) {
      cairo_set_fill_rule(cr, cmd.even_odd ? CAIRO_FILL_RULE_EVEN_ODD : CAIRO_FILL_RULE_WINDING);
      cairo_fill(cr);
    } else {
      cairo_set_line_width(cr, cmd.stroke_width);
      cairo_set_line_cap(cr, cmd.cap == 0u ? CAIRO_LINE_CAP_BUTT
                                           : (cmd.cap == 2u ? CAIRO_LINE_CAP_SQUARE : CAIRO_LINE_CAP_ROUND));
      cairo_set_line_join(cr, cmd.join == 0u ? CAIRO_LINE_JOIN_MITER
                                             : (cmd.join == 2u ? CAIRO_LINE_JOIN_BEVEL : CAIRO_LINE_JOIN_ROUND));
      cairo_set_miter_limit(cr, cmd.miter_limit);
      const auto dashes = player.dashes_for(cmd);
      if (!dashes.empty()) {
        double buf[NV_LOTTIE_MAX_DASH_ITEMS * 2u];
        const size_t n = std::min<size_t>(dashes.size(), NV_LOTTIE_MAX_DASH_ITEMS * 2u);
        for (size_t i = 0; i < n; ++i) buf[i] = dashes[i];
        cairo_set_dash(cr, buf, static_cast<int>(n), cmd.dash_offset);
      } else {
        cairo_set_dash(cr, nullptr, 0, 0.0);
      }
      cairo_stroke(cr);
    }
    if (grad != nullptr) cairo_pattern_destroy(grad);
  }
  while (groups > 0u) { cairo_pattern_destroy(cairo_pop_group(cr)); --groups; }
  cairo_restore(cr);
  return true;
}

LottieWidget::LottieWidget() {
  area_ = gtk_drawing_area_new();
  g_object_ref_sink(area_);
  gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), &LottieWidget::on_draw, this, nullptr);
  destroy_handler_ = g_signal_connect(area_, "destroy", G_CALLBACK(&LottieWidget::on_destroy), this);
}

LottieWidget::~LottieWidget() {
  if (area_ != nullptr) {
    stop_tick();
    if (destroy_handler_ != 0u) { g_signal_handler_disconnect(area_, destroy_handler_); destroy_handler_ = 0u; }
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(area_), nullptr, nullptr, nullptr);
    g_object_unref(area_);
    area_ = nullptr;
  }
}

bool LottieWidget::set_asset(std::span<const uint8_t> bytes) { const bool ok = player_.set_asset(bytes); sync_tick(); return ok; }
void LottieWidget::set_props(const lottie_cxx::LottieProps& props) { player_.set_props(props); sync_tick(); }
void LottieWidget::set_on_complete(lottie_cxx::LottiePlayer::CompleteCallback cb) { player_.set_on_complete(std::move(cb)); }

void LottieWidget::sync_tick() noexcept {
  if (area_ == nullptr) return;
  if (player_.is_active()) {
    if (tick_id_ == 0u) tick_id_ = gtk_widget_add_tick_callback(area_, &LottieWidget::on_tick, this, nullptr);
  } else {
    stop_tick();
  }
  gtk_widget_queue_draw(area_);
}

void LottieWidget::stop_tick() noexcept {
  if (area_ != nullptr && tick_id_ != 0u) { gtk_widget_remove_tick_callback(area_, tick_id_); tick_id_ = 0u; }
}

void LottieWidget::on_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  auto* self = static_cast<LottieWidget*>(data);
  if (self == nullptr || !self->player_.valid()) return;
  self->player_.step_now();
  (void)paint_lottie_cairo(cr, self->player_, 0.0f, 0.0f, static_cast<float>(width), static_cast<float>(height));
  if (!self->player_.is_active()) self->stop_tick();
}

gboolean LottieWidget::on_tick(GtkWidget* widget, GdkFrameClock*, gpointer data) {
  auto* self = static_cast<LottieWidget*>(data);
  if (self == nullptr || !self->player_.is_active()) { if (self) self->tick_id_ = 0u; return G_SOURCE_REMOVE; }
  gtk_widget_queue_draw(widget);
  return G_SOURCE_CONTINUE;
}

void LottieWidget::on_destroy(GtkWidget*, gpointer data) {
  if (auto* self = static_cast<LottieWidget*>(data)) { self->tick_id_ = 0u; self->destroy_handler_ = 0u; self->area_ = nullptr; }
}

}  // namespace nv::lottie_gtk
