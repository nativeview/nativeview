// Standalone Windows Direct2D Liquid Glass renderer (`nv::glass_windows::GlassRenderer`):
// O(1) shared 2-level downsampled backdrop blur pyramid (`1/2` + `1/4` reusable `ID2D1Bitmap1`
// targets), `CLSID_D2D1Saturation` + `CLSID_D2D1DisplacementMap` lens refraction, translucent
// wash/tint, and dual opposing specular rim highlight — zero `NvWinHost` / `SceneReader` required.
#pragma once

#include <nv/glass/spec.hpp>

#include <cstdint>
#include <unordered_set>
#include <vector>

#if defined(_WIN32)
#include <d2d1.h>
#include <d2d1_1.h>
#endif

namespace nv::glass_windows {

inline constexpr float kMaxD2DBlurSigma = 250.0f;

class GlassRenderer final {
 public:
  GlassRenderer() noexcept = default;
  ~GlassRenderer() noexcept { clear(); }

  GlassRenderer(const GlassRenderer&) = delete;
  GlassRenderer& operator=(const GlassRenderer&) = delete;

#if defined(_WIN32)
  bool paint(ID2D1RenderTarget* rt, ID2D1RenderTarget* resource_target, ID2D1SolidColorBrush* shared_brush,
             const glass_cxx::GlassSurfaceState& state, float x, float y, float width, float height,
             uint32_t surface_key = 1u) noexcept;

  bool paint(ID2D1RenderTarget* rt, const glass_cxx::GlassProps& props, float x, float y, float width, float height,
             uint32_t surface_key = 1u) noexcept {
    return paint(rt, rt, nullptr, props.to_surface_state(), x, y, width, height, surface_key);
  }
#else
  bool paint(const glass_cxx::GlassSurfaceState& state, float x, float y, float width, float height,
             uint32_t surface_key = 1u) noexcept;

  bool paint(const glass_cxx::GlassProps& props, float x, float y, float width, float height,
             uint32_t surface_key = 1u) noexcept {
    return paint(props.to_surface_state(), x, y, width, height, surface_key);
  }
#endif

  void invalidate_pyramid() noexcept {
    pyramid_dirty_ = true;
    painted_this_frame_.clear();
  }

  void clear() noexcept;
  void release_cached_resources() noexcept;

  [[nodiscard]] uint64_t pyramid_build_count() const noexcept { return pyramid_builds_; }

 private:
  std::unordered_set<uint32_t> painted_this_frame_;
  bool pyramid_dirty_ = true;
  uint64_t pyramid_builds_ = 0u;
#if defined(_WIN32)
  void bind_target(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc) noexcept;
  void release_target() noexcept;
  [[nodiscard]] bool ensure_effects(ID2D1DeviceContext* dc) noexcept;
  [[nodiscard]] bool ensure_backdrop_pyramid(ID2D1DeviceContext* dc, ID2D1Bitmap* target_bmp,
                                             uint32_t surface_key) noexcept;
  [[nodiscard]] ID2D1Bitmap* ensure_displacement_bitmap(ID2D1DeviceContext* dc, float w, float h, float radius,
                                                        float refraction) noexcept;

  ID2D1RenderTarget* target_ = nullptr;
  ID2D1DeviceContext* dc_ = nullptr;
  ID2D1Effect* scale_effect_ = nullptr;
  ID2D1Effect* blur_effect_ = nullptr;
  ID2D1Effect* crop_effect_ = nullptr;
  ID2D1Effect* sat_effect_ = nullptr;
  ID2D1Effect* disp_effect_ = nullptr;
  ID2D1Bitmap1* full_copy_ = nullptr;
  ID2D1Bitmap1* mip0_ = nullptr;
  ID2D1Bitmap1* mip1_ = nullptr;
  uint32_t pyramid_src_w_ = 0u;
  uint32_t pyramid_src_h_ = 0u;
  ID2D1Bitmap* disp_bitmap_ = nullptr;
  uint64_t disp_key_ = 0u;
  std::vector<uint8_t> disp_scratch_;
#endif
};

}  // namespace nv::glass_windows
