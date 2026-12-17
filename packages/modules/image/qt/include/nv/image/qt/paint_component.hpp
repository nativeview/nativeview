// `nv.image` Qt 6 `PaintComponent` plugin (shared by Qt Widgets & Qt Quick) + `NvQtImageCache`
// backed by the shared Rust `nv_image_cache_*` C ABI.
#pragma once

#include <nv/qt/component.hpp>

#include <nv/image/cache_abi.h>
#include <nv/image/source.hpp>
#include <nv/image/paint_state.hpp>

#include <QColor>
#include <QImage>
#include <QPainter>
#include <QRectF>
#include <QSizeF>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>
#include <unordered_map>

namespace nv::image_qt {

/// Decodes `src` into a premultiplied image (null when unsupported or undecodable).
[[nodiscard]] QImage decode_image(const nv::image::ImageSource& src);

/// Destination and source rects of an image of `image` logical size drawn into `box` with
/// `framing` (a bare `NV_IMAGE_FIT_*` converts; delegates to `nv::media_fit::compute_placement`);
/// `false` when nothing is visible.
[[nodiscard]] bool image_fit_rects(const nv::media_fit::Framing& framing, const QRectF& box, const QSizeF& image,
                                   QRectF& out_dst, QRectF& out_src) noexcept;

/// `image` recolored with `tint` (alpha kept), as for `nv.image.tint`.
[[nodiscard]] QImage tinted_image(const QImage& image, const QColor& tint);

/// Paints `image` into `box` with `framing` and `sampling`.
bool paint_image(QPainter& p, const QRectF& box, const QImage& image,
                 const nv::media_fit::Framing& framing, uint8_t sampling = NV_IMAGE_SAMPLING_AUTO);

class NvQtImageCache {
 public:
  explicit NvQtImageCache(size_t max_entries = 64u);
  ~NvQtImageCache();

  NvQtImageCache(const NvQtImageCache&) = delete;
  NvQtImageCache& operator=(const NvQtImageCache&) = delete;

  /// Cached decode of `src` (implicitly shared; null when undecodable, which is not cached).
  [[nodiscard]] QImage get(const nv::image::ImageSource& src);
  /// Precomputed-key overload: avoids re-hashing `encoded` bytes or allocating on hits.
  [[nodiscard]] QImage get(const nv::image::ImageSource& src, std::string_view cache_key);

  void clear();
  void trim_memory(NvMemoryPressureLevel level) noexcept;
  [[nodiscard]] size_t size() const noexcept;
  [[nodiscard]] uint64_t hits() const noexcept { return hits_; }
  [[nodiscard]] uint64_t misses() const noexcept { return misses_; }

 private:
  static void evict_entry(uintptr_t user_handle, void* ctx);

  NvImageCache* cache_ = nullptr;
  uint64_t hits_ = 0u;
  uint64_t misses_ = 0u;
};

/// Realizing `QtPaintComponent` for `nv.image` nodes (shared by Qt Widgets & Qt Quick).
class QtImagePaintComponent final : public nv::qt::QtPaintComponent {
 public:
  explicit QtImagePaintComponent(size_t max_cache_entries = 64u) : cache_(max_cache_entries) {}

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_IMAGE_KEY; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator,
                     bool full) override;

  bool paint(nv::qt::QtPaintContext& ctx, uint32_t node_id,
             const NvLayoutRect& content_rect) override;

  void attach_host(nv::qt::QtHost* host) noexcept override { host_ = host; }
  void clear() noexcept override;
  void prune_resources() noexcept override;
  void on_memory_pressure(NvMemoryPressureLevel level) noexcept override;

  [[nodiscard]] const NvQtImageCache& cache() const noexcept { return cache_; }
  [[nodiscard]] const nv::image::ImagePaintState::Entry* entry_for(uint32_t node_id) const noexcept {
    return state_.find(node_id);
  }
  [[nodiscard]] QImage resolved_image_for(uint32_t node_id) const;

 private:
  struct Resolved {
    QImage image;
    std::optional<uint32_t> tint;
  };

  static void on_drop(void* ctx, uint32_t node_id) noexcept;
  static void on_update(void* ctx, uint32_t node_id, const nv::image::ImagePaintState::Entry& entry,
                        nv::image::ChangeFlags changes);
  QImage resolve_entry(const nv::image::ImagePaintState::Entry& entry);

  nv::qt::QtHost* host_ = nullptr;
  nv::image::ImagePaintState state_;
  NvQtImageCache cache_;
  std::unordered_map<uint32_t, Resolved> resolved_;
};

/// Creates the `nv.image` `QtPaintComponent` plugin (shared by Qt Widgets & Qt Quick).
[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_image_paint_component();

}  // namespace nv::image_qt
