#include <nv/particles/gtk/paint_component.hpp>

#include <cairo.h>

#include <algorithm>
#include <cmath>

namespace nv::particles_gtk {

void GtkParticlesPaintComponent::prepare_batch(
    const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
    std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
    std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
    host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, invalidator, full);
}

bool paint_particles_cairo(cairo_t* cr, const particles_cxx::ParticlePool& pool,
                           const particles_cxx::ParticleConfig& config, float x, float y, float w,
                           float h) noexcept {
  if (cr == nullptr || w <= 0.0f || h <= 0.0f || pool.active_count() == 0u) return false;

  cairo_save(cr);
  cairo_new_path(cr);
  cairo_translate(cr, x, y);
  if (config.clip_to_bounds()) {
    cairo_rectangle(cr, 0.0, 0.0, w, h);
    cairo_clip(cr);
  }

  const size_t n = pool.active_count();
  const particles_cxx::Particle* pts = pool.data();
  for (size_t i = 0; i < n; ++i) {
    const auto& p = pts[i];
    const double alpha = static_cast<double>(p.alpha()) * (static_cast<double>(p.color.a()) / 255.0);
    if (alpha <= 0.004) continue;
    const double sz = static_cast<double>(p.size * p.life_scale());
    if (sz <= 0.25) continue;

    const double r = static_cast<double>(p.color.r()) / 255.0;
    const double g = static_cast<double>(p.color.g()) / 255.0;
    const double b = static_cast<double>(p.color.b()) / 255.0;

    cairo_save(cr);
    cairo_translate(cr, p.x, p.y);
    cairo_rotate(cr, p.rotation);

    if (p.shape == particles_cxx::ParticleShape::Confetti) {
      const double tumble = static_cast<double>(p.tumble_scale_x());
      const double shade = 0.72 + 0.28 * tumble;
      cairo_set_source_rgba(cr, r * shade, g * shade, b * shade, alpha);
      const double hw = sz * 0.34 * tumble;
      const double hh = sz * 0.62;
      cairo_rectangle(cr, -hw, -hh, hw * 2.0, hh * 2.0);
      cairo_fill(cr);
    } else if (p.shape == particles_cxx::ParticleShape::Circle) {
      cairo_set_source_rgba(cr, r, g, b, alpha);
      cairo_arc(cr, 0.0, 0.0, sz * 0.5, 0.0, 2.0 * M_PI);
      cairo_fill(cr);
    } else if (p.shape == particles_cxx::ParticleShape::Star ||
               p.shape == particles_cxx::ParticleShape::Sparkle) {
      cairo_set_source_rgba(cr, r, g, b, alpha);
      const int points = p.shape == particles_cxx::ParticleShape::Star ? 5 : 4;
      const double outer = sz * (points == 5 ? 0.62 : 0.68);
      const double inner = outer * (points == 5 ? 0.42 : 0.22);
      const double start = points == 5 ? -M_PI * 0.5 : 0.0;
      const double step = M_PI / static_cast<double>(points);
      for (int k = 0; k < points * 2; ++k) {
        const double rad = (k % 2 == 0) ? outer : inner;
        const double th = start + static_cast<double>(k) * step;
        if (k == 0) cairo_move_to(cr, std::cos(th) * rad, std::sin(th) * rad);
        else cairo_line_to(cr, std::cos(th) * rad, std::sin(th) * rad);
      }
      cairo_close_path(cr);
      cairo_fill(cr);
    } else {
      cairo_set_source_rgba(cr, r, g, b, alpha);
      cairo_set_line_width(cr, std::max(1.5, sz * 0.18));
      cairo_arc(cr, 0.0, 0.0, sz * 0.52, 0.0, 2.0 * M_PI);
      cairo_stroke(cr);
    }
    cairo_restore(cr);
  }

  cairo_restore(cr);
  return true;
}

bool GtkParticlesPaintComponent::paint(nv::gtk::GtkPaintContext& ctx, uint32_t node_id,
                                       const NvLayoutRect& content_rect) {
  const float w = content_rect.width;
  const float h = content_rect.height;
  if (ctx.cr == nullptr || w <= 0.0f || h <= 0.0f) return false;
  auto* entry = state_.step_for_paint(node_id, w, h);
  if (entry == nullptr) return false;
  return paint_particles_cairo(ctx.cr, entry->pool, entry->config, content_rect.x, content_rect.y, w, h);
}

std::unique_ptr<nv::gtk::GtkPaintComponent> make_particles_paint_component() {
  return std::make_unique<GtkParticlesPaintComponent>();
}

}  // namespace nv::particles_gtk
