// `nve.image` Windows `PaintComponent` plugin (portable snapshot state + Direct2D/WIC bitmap cache
// and painter under `#if defined(_WIN32)`).
#pragma once

#include <NveWinComponent.hpp>

#include <nve/image/image_source.hpp>
#include <nve/image/paint_state.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#if defined(_WIN32)
#include <d2d1.h>
struct IWICImagingFactory;
#endif

namespace nve::image_windows {

#if defined(_WIN32)
/// Target-owned Direct2D bitmap cache decoded via WIC and bounded by the shared Rust
/// `nve_image_cache_*` C ABI.
class D2DImageCache {
 public:
  explicit D2DImageCache(size_t max_entries = 64u) noexcept : max_entries_(max_entries) {}
  ~D2DImageCache() { release(); }
  D2DImageCache(const D2DImageCache&) = delete;
  D2DImageCache& operator=(const D2DImageCache&) = delete;

  /// Bitmap of `src` on `rt` (decoded on a miss; `nullptr` when unsupported/undecodable).
  /// Borrowed until `release()` or eviction.
  ID2D1Bitmap* bitmap(ID2D1RenderTarget* rt, const nve::image::ImageSource& src,
                      std::optional<uint32_t> tint = std::nullopt);
  ID2D1Bitmap* bitmap(ID2D1RenderTarget* rt, const nve::image::ImageSource& src,
                      std::string_view cache_key, std::optional<uint32_t> tint = std::nullopt);

  void clear_bitmaps() noexcept;
  void release() noexcept;

 private:
  static void evict_bitmap(uintptr_t handle, void* ctx) noexcept;
  void bind_target(ID2D1RenderTarget* rt) noexcept;
  ID2D1Bitmap* decode(ID2D1RenderTarget* rt, const nve::image::ImageSource& src,
                      std::optional<uint32_t> tint);

  ID2D1RenderTarget* target_ = nullptr;
  IWICImagingFactory* wic_ = nullptr;
  bool com_ = false;
  void* bitmap_cache_ = nullptr;  // owned `NveImageCache*`
  size_t max_entries_ = 64u;
};
#endif

/// Realizing `WinPaintComponent` for `nve.image` nodes.
class WinImagePaintComponent final : public nve::win::WinPaintComponent {
 public:
  WinImagePaintComponent() = default;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_IMAGE_KEY; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator,
                     bool full) override;

  bool paint(nve::win::WinPaintContext& ctx, uint32_t node_id,
             const NveLayoutRect& content_rect) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;

  [[nodiscard]] const nve::image::ImagePaintState::Entry* entry_for(uint32_t node_id) const noexcept {
    return state_.find(node_id);
  }

 private:
  nve::image::ImagePaintState state_;
#if defined(_WIN32)
  D2DImageCache cache_;
#endif
};

/// Creates the `nve.image` `WinPaintComponent` plugin.
[[nodiscard]] std::unique_ptr<nve::win::WinPaintComponent> make_image_paint_component();

}  // namespace nve::image_windows
