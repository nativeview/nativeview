// `nv.image` Windows `PaintComponent` plugin (portable snapshot state + Direct2D/WIC bitmap cache
// and painter under `#if defined(_WIN32)`).
#pragma once

#include <NvWinComponent.hpp>

#include <nv/image/image_source.hpp>
#include <nv/image/paint_state.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>

#if defined(_WIN32)
#include <d2d1.h>
struct IWICImagingFactory;
#endif

namespace nv::image_windows {

#if defined(_WIN32)
/// Target-owned Direct2D bitmap cache decoded via WIC and bounded by the shared Rust
/// `nv_image_cache_*` C ABI.
class D2DImageCache {
 public:
  explicit D2DImageCache(size_t max_entries = 64u) noexcept : max_entries_(max_entries) {}
  ~D2DImageCache() { release(); }
  D2DImageCache(const D2DImageCache&) = delete;
  D2DImageCache& operator=(const D2DImageCache&) = delete;

  /// Bitmap of `src` on `rt` (decoded on a miss; `nullptr` when unsupported/undecodable).
  /// Borrowed until `clear_bitmaps()`, `release()`, or eviction.
  ID2D1Bitmap* bitmap(ID2D1RenderTarget* rt, const nv::image::ImageSource& src,
                      std::optional<uint32_t> tint = std::nullopt);
  /// Zero-allocation hit path when `full_cache_key` is already precomputed (incorporating `tint`
  /// when present, e.g. `base_key + '\0' + 8-hex`).
  ID2D1Bitmap* bitmap(ID2D1RenderTarget* rt, const nv::image::ImageSource& src,
                      std::string_view full_cache_key, std::optional<uint32_t> tint = std::nullopt);

  /// Releases target-owned bitmaps and unbinds `target_`, keeping `wic_` / COM alive for reuse.
  void clear_bitmaps() noexcept;
  /// Trims cached bitmaps under OS memory pressure (`NV_MEMORY_PRESSURE_*`).
  void trim_memory(NvMemoryPressureLevel level) noexcept;
  /// Full teardown (bitmaps, cache handle, WIC factory, COM).
  void release() noexcept;

 private:
  static void evict_bitmap(uintptr_t handle, void* ctx) noexcept;
  void bind_target(ID2D1RenderTarget* rt) noexcept;
  ID2D1Bitmap* decode(ID2D1RenderTarget* rt, const nv::image::ImageSource& src,
                      std::optional<uint32_t> tint);

  ID2D1RenderTarget* target_ = nullptr;
  IWICImagingFactory* wic_ = nullptr;
  bool com_ = false;
  void* bitmap_cache_ = nullptr;  // owned `NvImageCache*`
  size_t max_entries_ = 64u;
};
#endif

/// Realizing `WinPaintComponent` for `nv.image` nodes.
class WinImagePaintComponent final : public nv::win::WinPaintComponent {
 public:
  WinImagePaintComponent() = default;

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_IMAGE_KEY; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator,
                     bool full) override;

  bool paint(nv::win::WinPaintContext& ctx, uint32_t node_id,
             const NvLayoutRect& content_rect) override;

  void clear() noexcept override;
  void prune_resources() noexcept override;
  void on_memory_pressure(NvMemoryPressureLevel level) noexcept override;

  [[nodiscard]] const nv::image::ImagePaintState::Entry* entry_for(uint32_t node_id) const noexcept {
    return state_.find(node_id);
  }

 private:
#if defined(_WIN32)
  static void on_drop(void* ctx, uint32_t node_id) noexcept;
  static void on_update(void* ctx, uint32_t node_id, const nv::image::ImagePaintState::Entry& entry,
                        nv::image::ChangeFlags changes);
#endif

  nv::image::ImagePaintState state_;
#if defined(_WIN32)
  D2DImageCache cache_;
  /// Precomputed composite keys (`base_key + '\0' + hex8(tint)`) stored only for tinted nodes.
  std::unordered_map<uint32_t, std::string> tinted_keys_;
#endif
};

/// Creates the `nv.image` `WinPaintComponent` plugin.
[[nodiscard]] std::unique_ptr<nv::win::WinPaintComponent> make_image_paint_component();

}  // namespace nv::image_windows
