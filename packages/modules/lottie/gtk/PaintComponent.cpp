#include <nv/lottie/gtk/paint_component.hpp>

#include <cairo.h>

namespace nv::lottie_gtk {

void GtkLottiePaintComponent::prepare_batch(
    const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
    std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
    std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
    host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                       resources, invalidator, full);
}

bool GtkLottiePaintComponent::paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id,
                                    const NvLayoutRect& content_rect) {
  const float w = content_rect.width;
  const float h = content_rect.height;
  if (ctx.snapshot == nullptr || w <= 0.0f || h <= 0.0f) return false;
  auto* entry = state_.step_for_paint(node_id);
  if (entry == nullptr) return false;
  const auto cmds = entry->evaluator.commands();
  if (cmds.empty()) return false;

  const graphene_rect_t bounds = GRAPHENE_RECT_INIT(content_rect.x, content_rect.y, w, h);
  cairo_t* cr = gtk_snapshot_append_cairo(ctx.snapshot, &bounds);
  if (cr == nullptr) return false;

  cairo_translate(cr, content_rect.x, content_rect.y);
  cairo_rectangle(cr, 0.0, 0.0, w, h);
  cairo_clip(cr);

  const auto xf = lottie_cxx::compute_fit_transform(entry->header.width, entry->header.height, w, h,
                                                    entry->config.fit);
  cairo_matrix_t mat{xf.a, xf.b, xf.c, xf.d, xf.tx, xf.ty};
  cairo_transform(cr, &mat);

  for (const auto& cmd : cmds) {
    const auto pcmds = entry->evaluator.path_cmds_for(cmd);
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

  cairo_destroy(cr);
  return true;
}

std::unique_ptr<nv::gtk::GtkPaintComponent> make_lottie_paint_component() {
  return std::make_unique<GtkLottiePaintComponent>();
}

}  // namespace nv::lottie_gtk
