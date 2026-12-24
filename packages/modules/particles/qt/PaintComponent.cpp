#include <nv/particles/qt/paint_component.hpp>

#include <QPainter>
#include <QPainterPath>
#include <QPen>

#include <algorithm>
#include <cmath>

namespace nv::particles_qt {

void QtParticlesPaintComponent::prepare_batch(
    const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
    std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
    std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
    host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, invalidator, full);
}

bool paint_particles_qt(QPainter& painter, const particles_cxx::ParticlePool& pool,
                        const particles_cxx::ParticleConfig& config, float x, float y, float w,
                        float h) {
  if (w <= 0.0f || h <= 0.0f || pool.active_count() == 0u) return false;

  painter.save();
  painter.setRenderHint(QPainter::Antialiasing, true);
  if (config.clip_to_bounds()) {
    painter.setClipRect(QRectF(x, y, w, h), Qt::IntersectClip);
  }
  painter.translate(x, y);

  const size_t n = pool.active_count();
  const particles_cxx::Particle* pts = pool.data();
  for (size_t i = 0; i < n; ++i) {
    const auto& p = pts[i];
    const int alpha = std::clamp(
        static_cast<int>(std::lround(p.alpha() * static_cast<float>(p.color.a()))), 0, 255);
    if (alpha == 0) continue;
    const qreal sz = static_cast<qreal>(p.size * p.life_scale());
    if (sz <= 0.25) continue;

    painter.save();
    painter.translate(p.x, p.y);
    painter.rotate(static_cast<qreal>(p.rotation) * (180.0 / particles_cxx::kPi));

    if (p.shape == particles_cxx::ParticleShape::Confetti) {
      const float tumble = p.tumble_scale_x();
      const float shade = 0.72f + 0.28f * tumble;
      const QColor col(static_cast<int>(p.color.r() * shade),
                       static_cast<int>(p.color.g() * shade),
                       static_cast<int>(p.color.b() * shade), alpha);
      const qreal hw = sz * 0.34 * static_cast<qreal>(tumble);
      const qreal hh = sz * 0.62;
      painter.fillRect(QRectF(-hw, -hh, hw * 2.0, hh * 2.0), col);
    } else if (p.shape == particles_cxx::ParticleShape::Circle) {
      painter.setPen(Qt::NoPen);
      painter.setBrush(QColor(p.color.r(), p.color.g(), p.color.b(), alpha));
      const qreal rad = sz * 0.5;
      painter.drawEllipse(QPointF(0.0, 0.0), rad, rad);
    } else if (p.shape == particles_cxx::ParticleShape::Star ||
               p.shape == particles_cxx::ParticleShape::Sparkle) {
      const int points = p.shape == particles_cxx::ParticleShape::Star ? 5 : 4;
      const qreal outer = sz * (points == 5 ? 0.62 : 0.68);
      const qreal inner = outer * (points == 5 ? 0.42 : 0.22);
      const qreal start = points == 5 ? -particles_cxx::kPi * 0.5 : 0.0;
      const qreal step = particles_cxx::kPi / static_cast<qreal>(points);
      QPainterPath path;
      for (int k = 0; k < points * 2; ++k) {
        const qreal rad = (k % 2 == 0) ? outer : inner;
        const qreal th = start + static_cast<qreal>(k) * step;
        const QPointF pt(std::cos(th) * rad, std::sin(th) * rad);
        if (k == 0) path.moveTo(pt);
        else path.lineTo(pt);
      }
      path.closeSubpath();
      painter.fillPath(path, QColor(p.color.r(), p.color.g(), p.color.b(), alpha));
    } else {
      painter.setBrush(Qt::NoBrush);
      painter.setPen(QPen(QColor(p.color.r(), p.color.g(), p.color.b(), alpha),
                          std::max<qreal>(1.5, sz * 0.18)));
      const qreal rad = sz * 0.52;
      painter.drawEllipse(QPointF(0.0, 0.0), rad, rad);
    }
    painter.restore();
  }

  painter.restore();
  return true;
}

bool QtParticlesPaintComponent::paint(nv::qt::QtPaintContext& ctx, uint32_t node_id,
                                      const NvLayoutRect& content_rect) {
  const float w = content_rect.width;
  const float h = content_rect.height;
  if (ctx.painter == nullptr || w <= 0.0f || h <= 0.0f) return false;
  auto* entry = state_.step_for_paint(node_id, w, h);
  if (entry == nullptr) return false;
  return paint_particles_qt(*ctx.painter, entry->pool, entry->config, content_rect.x, content_rect.y, w, h);
}

std::unique_ptr<nv::qt::QtPaintComponent> make_particles_paint_component() {
  return std::make_unique<QtParticlesPaintComponent>();
}

}  // namespace nv::particles_qt
