// `nv.glass` Windows Direct2D `PaintComponent` (`nv::glass_windows`):
// O(1) shared 2-level downsampled backdrop blur pyramid (`1/2` and `1/4` reusable `ID2D1Bitmap1`
// targets built once per dirty frame via `CLSID_D2D1Scale` + `CLSID_D2D1GaussianBlur`, 0 Hz at
// rest), sampled per glass surface through `CLSID_D2D1Saturation` + `CLSID_D2D1DisplacementMap`
// (driven by `nv::glass_cxx::fill_lens_displacement_bgra`), plus translucent wash/tint and dual
// opposing specular rim highlight (`ID2D1LinearGradientBrush`).
#pragma once

#include <nv/glass/spec.hpp>
#include <nv/windows/component.hpp>

#include <cstdint>
#include <memory>
#include <unordered_set>
#include <vector>

#if defined(_WIN32)
#include <d2d1.h>
#include <d2d1_1.h>
#endif

namespace nv::glass_windows {

inline constexpr float kMaxD2DBlurSigma = 250.0f;

class WinGlassPaintComponent final : public nv::win::WinPaintComponent {
 public:
  WinGlassPaintComponent() noexcept = default;
  ~WinGlassPaintComponent() noexcept override;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_GLASS_KEY; }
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
  [[nodiscard]] uint64_t pyramid_build_count() const noexcept { return pyramid_builds_; }

 private:
  glass_cxx::GlassPaintState state_;
  std::unordered_set<uint32_t> painted_this_frame_;
  bool pyramid_dirty_ = true;
  uint64_t pyramid_builds_ = 0u;
#if defined(_WIN32)
  void bind_target(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc) noexcept;
  void release_target() noexcept;
  [[nodiscard]] bool ensure_effects(ID2D1DeviceContext* dc) noexcept;
  [[nodiscard]] bool ensure_backdrop_pyramid(ID2D1DeviceContext* dc, ID2D1Bitmap* target_bmp,
                                             uint32_t node_id) noexcept;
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

[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_glass_paint_component();

}  // namespace nv::glass_windows
