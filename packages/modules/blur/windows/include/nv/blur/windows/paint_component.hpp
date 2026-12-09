// `nv.blur_surface` Windows Direct2D `PaintComponent` plugin (`nv::blur_windows`) using
// `CLSID_D2D1GaussianBlur` (`ID2D1Effect`) with rounded / G2 continuous squircle clip and tint fallback.
#pragma once

#include <nv/blur/spec.hpp>
#include <nv/windows/component.hpp>

#include <cstdint>
#include <memory>

#if defined(_WIN32)
#include <d2d1.h>
#include <d2d1_1.h>
#endif

namespace nv::blur_windows {

/// Maximum Gaussian blur standard deviation supported by Direct2D `CLSID_D2D1GaussianBlur`.
inline constexpr float kMaxD2DBlurSigma = 250.0f;

/// 2D affine matrix in Direct2D row-vector convention (`x' = x*m11 + y*m21 + dx`).
struct Matrix2D {
  float m11 = 1.0f;
  float m12 = 0.0f;
  float m21 = 0.0f;
  float m22 = 1.0f;
  float dx = 0.0f;
  float dy = 0.0f;
};

/// Clamped device-pixel backdrop capture rect plus the exact unshifted DIP origin and scaled
/// Gaussian sigma needed to draw the blurred capture with an identity transform.
struct BackdropCaptureRect {
  uint32_t x0 = 0u;
  uint32_t y0 = 0u;
  uint32_t x1 = 0u;
  uint32_t y1 = 0u;
  float dip_x = 0.0f;
  float dip_y = 0.0f;
  float blur_sigma_dip = 0.0f;

  [[nodiscard]] uint32_t width() const noexcept { return x1 > x0 ? x1 - x0 : 0u; }
  [[nodiscard]] uint32_t height() const noexcept { return y1 > y0 ? y1 - y0 : 0u; }
  [[nodiscard]] bool empty() const noexcept { return width() == 0u || height() == 0u; }
};

/// Computes the `ceil(3 * sigma)`-padded, target-clamped device-pixel capture rectangle for
/// `dst` under `xform` and `(dpi_x, dpi_y)`, along with the unshifted device-space DIP draw origin.
[[nodiscard]] BackdropCaptureRect compute_backdrop_capture_rect(const NvLayoutRect& dst, const Matrix2D& xform,
                                                                float dpi_x, float dpi_y, uint32_t bmp_w,
                                                                uint32_t bmp_h, float sigma_dip) noexcept;

/// `nv.blur_surface` Windows Direct2D `PaintComponent` backed by `nv::blur_cxx`,
/// Direct2D 1.1 `CLSID_D2D1GaussianBlur` `ID2D1Effect`, and COM-refcounted render-target /
/// device-lost cleanup (rounded/continuous corner clipping and node opacity are applied by
/// `D2DRenderer`).
class WinBlurPaintComponent final : public nv::win::WinPaintComponent {
 public:
  WinBlurPaintComponent() noexcept = default;
  ~WinBlurPaintComponent() noexcept override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BLUR_SURFACE_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override;

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;
  void on_memory_pressure(NvMemoryPressureLevel level) noexcept override;

  [[nodiscard]] size_t tracked_node_count() const noexcept { return state_.size(); }

 private:
  blur_cxx::BlurPaintState state_;
#if defined(_WIN32)
  struct BackdropInput {
    ID2D1Image* image = nullptr;
    bool is_device_space = false;
    float dip_x = 0.0f;
    float dip_y = 0.0f;
    float blur_sigma_dip = 0.0f;
  };

  void bind_target(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc) noexcept;
  void release_target() noexcept;
  [[nodiscard]] bool ensure_effects(ID2D1DeviceContext* dc) noexcept;
  [[nodiscard]] BackdropInput capture_or_flood_backdrop(ID2D1DeviceContext* dc,
                                                        const blur_cxx::BlurSurfaceState& entry,
                                                        const D2D1_RECT_F& dst, float sigma) noexcept;

  ID2D1RenderTarget* target_ = nullptr;
  ID2D1DeviceContext* dc_ = nullptr;
  ID2D1Effect* blur_effect_ = nullptr;
  ID2D1Effect* flood_effect_ = nullptr;
  ID2D1Bitmap* backdrop_copy_ = nullptr;
  UINT32 backdrop_copy_w_ = 0u;
  UINT32 backdrop_copy_h_ = 0u;
#endif
};

/// Factory creating the Windows Direct2D `nv.blur_surface` `PaintComponent`.
[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_blur_paint_component();

}  // namespace nv::blur_windows
