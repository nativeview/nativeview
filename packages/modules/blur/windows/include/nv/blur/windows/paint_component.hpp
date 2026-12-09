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

/// `nv.blur_surface` Windows Direct2D `PaintComponent` backed by `nv::blur_cxx`,
/// Direct2D 1.1 `CLSID_D2D1GaussianBlur` `ID2D1Effect`, rounded/continuous clip geometry,
/// and COM-refcounted render-target / device-lost cleanup.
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
  void bind_target(ID2D1RenderTarget* rt, ID2D1DeviceContext* dc) noexcept;
  void release_target() noexcept;
  [[nodiscard]] bool ensure_effects(ID2D1DeviceContext* dc) noexcept;
  [[nodiscard]] ID2D1Image* capture_or_flood_backdrop(ID2D1DeviceContext* dc, const blur_cxx::BlurSurfaceState& entry,
                                                      const D2D1_RECT_F& dst) noexcept;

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
