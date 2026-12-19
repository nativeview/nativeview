#include <nv/lottie/qt/paint_component.hpp>

#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QTransform>

namespace nv::lottie_qt {

void QtLottiePaintComponent::prepare_batch(
    const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
    std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
    std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
    host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                       resources, invalidator, full);
}

bool QtLottiePaintComponent::paint(nv::qt::QtPaintContext& ctx, uint32_t node_id,
                                   const NvLayoutRect& content_rect) {
  const float w = content_rect.width;
  const float h = content_rect.height;
  if (ctx.painter == nullptr || w <= 0.0f || h <= 0.0f) return false;
  auto* entry = state_.step_for_paint(node_id);
  if (entry == nullptr) return false;
  const auto cmds = entry->evaluator.commands();
  if (cmds.empty()) return false;

  QPainter& painter = *ctx.painter;
  painter.save();
  painter.setRenderHint(QPainter::Antialiasing, true);
  painter.setClipRect(QRectF(content_rect.x, content_rect.y, w, h), Qt::IntersectClip);
  painter.translate(content_rect.x, content_rect.y);

  const auto xf = lottie_cxx::compute_fit_transform(entry->header.width, entry->header.height, w, h,
                                                    entry->config.fit);
  painter.setTransform(QTransform(xf.a, xf.b, xf.c, xf.d, xf.tx, xf.ty), true);

  for (const auto& cmd : cmds) {
    const auto pcmds = entry->evaluator.path_cmds_for(cmd);
    if (pcmds.empty()) continue;
    QPainterPath path;
    path.setFillRule(cmd.even_odd ? Qt::OddEvenFill : Qt::WindingFill);
    for (const auto& pc : pcmds) {
      switch (pc.kind) {
        case lottie_cxx::PathCmdKind::MoveTo:
          path.moveTo(pc.x1, pc.y1);
          break;
        case lottie_cxx::PathCmdKind::LineTo:
          path.lineTo(pc.x1, pc.y1);
          break;
        case lottie_cxx::PathCmdKind::CubicTo:
          path.cubicTo(pc.x1, pc.y1, pc.x2, pc.y2, pc.x3, pc.y3);
          break;
        case lottie_cxx::PathCmdKind::Close:
          path.closeSubpath();
          break;
      }
    }
    const QColor col(cmd.r, cmd.g, cmd.b, cmd.a);
    if (!cmd.is_stroke) {
      painter.fillPath(path, col);
    } else {
      QPen pen(col, cmd.stroke_width);
      pen.setCapStyle(cmd.cap == 0u ? Qt::FlatCap
                                    : (cmd.cap == 2u ? Qt::SquareCap : Qt::RoundCap));
      pen.setJoinStyle(cmd.join == 0u ? Qt::MiterJoin
                                      : (cmd.join == 2u ? Qt::BevelJoin : Qt::RoundJoin));
      pen.setMiterLimit(cmd.miter_limit);
      painter.setBrush(Qt::NoBrush);
      painter.setPen(pen);
      painter.drawPath(path);
    }
  }

  painter.restore();
  return true;
}

std::unique_ptr<nv::qt::QtPaintComponent> make_lottie_paint_component() {
  return std::make_unique<QtLottiePaintComponent>();
}

}  // namespace nv::lottie_qt
