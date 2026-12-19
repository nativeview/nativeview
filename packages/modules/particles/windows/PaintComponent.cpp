#include <nv/particles/windows/paint_component.hpp>

#include <algorithm>
#include <cmath>

#if defined(_WIN32)
#include <d2d1.h>
#endif

namespace nv::particles_windows {

void WinParticlesPaintComponent::prepare_batch(
    const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
    std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
    std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
    host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, invalidator, full);
}

bool WinParticlesPaintComponent::paint(nv::win::WinPaintContext& ctx, uint32_t node_id,
                                       const NvLayoutRect& content_rect) {
  const float w = content_rect.width;
  const float h = content_rect.height;
  if (w <= 0.0f || h <= 0.0f) return false;
  auto* entry = state_.step_for_paint(node_id, w, h);
  if (entry == nullptr || entry->pool.active_count() == 0u) return false;

#if defined(_WIN32)
  ID2D1RenderTarget* rt = ctx.render_target;
  if (rt == nullptr) return false;
  ID2D1SolidColorBrush* brush = nullptr;
  if (FAILED(rt->CreateSolidColorBrush(D2D1::ColorF(1.0f, 1.0f, 1.0f, 1.0f), &brush)) ||
      brush == nullptr) {
    return false;
  }

  D2D1_MATRIX_3X2_F saved{};
  rt->GetTransform(&saved);
  if (entry->config.clip_to_bounds()) {
    rt->PushAxisAlignedClip(
        D2D1::RectF(content_rect.x, content_rect.y, content_rect.x + w, content_rect.y + h),
        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  }

  const size_t n = entry->pool.active_count();
  const particles_cxx::Particle* pts = entry->pool.data();
  for (size_t i = 0; i < n; ++i) {
    const auto& p = pts[i];
    const float alpha = p.alpha() * (static_cast<float>(p.color.a()) / 255.0f);
    if (alpha <= 0.004f) continue;
    const float sz = p.size * p.life_scale();
    if (sz <= 0.25f) continue;
    const float deg = p.rotation * (180.0f / particles_cxx::kPi);
    const D2D1::Matrix3x2F xform =
        D2D1::Matrix3x2F::Rotation(deg) *
        D2D1::Matrix3x2F::Translation(content_rect.x + p.x, content_rect.y + p.y) *
        saved;
    rt->SetTransform(xform);

    const float r = static_cast<float>(p.color.r()) / 255.0f;
    const float g = static_cast<float>(p.color.g()) / 255.0f;
    const float b = static_cast<float>(p.color.b()) / 255.0f;
    if (p.shape == particles_cxx::ParticleShape::Confetti) {
      const float tumble = p.tumble_scale_x();
      const float shade = 0.72f + 0.28f * tumble;
      brush->SetColor(D2D1::ColorF(r * shade, g * shade, b * shade, alpha));
      const float hw = sz * 0.34f * tumble;
      const float hh = sz * 0.62f;
      rt->FillRectangle(D2D1::RectF(-hw, -hh, hw, hh), brush);
    } else if (p.shape == particles_cxx::ParticleShape::Ring) {
      brush->SetColor(D2D1::ColorF(r, g, b, alpha));
      const float rad = sz * 0.52f;
      rt->DrawEllipse(D2D1::Ellipse(D2D1::Point2F(0.0f, 0.0f), rad, rad), brush,
                      std::max(1.5f, sz * 0.18f));
    } else {
      brush->SetColor(D2D1::ColorF(r, g, b, alpha));
      const float rad = sz * 0.50f;
      rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(0.0f, 0.0f), rad, rad), brush);
    }
  }

  rt->SetTransform(saved);
  if (entry->config.clip_to_bounds()) {
    rt->PopAxisAlignedClip();
  }
  brush->Release();
  return true;
#else
  (void)ctx;
  return true;
#endif
}

std::unique_ptr<nv::win::WinPaintComponent> make_particles_paint_component() {
  return std::make_unique<WinParticlesPaintComponent>();
}

}  // namespace nv::particles_windows
