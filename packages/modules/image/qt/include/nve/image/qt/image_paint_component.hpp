// `nve.image` Qt 6 `PaintComponent` plugin (shared by Qt Widgets & Qt Quick) + `NveQtImageCache`
// backed by the shared Rust `nve_image_cache_*` C ABI.
#pragma once

#include <NveQtComponent.hpp>

#include <nve/image/image_cache_abi.h>
#include <nve/image/image_source.hpp>
#include <nve/image/paint_state.hpp>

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

namespace nve::image_qt {

/// Decodes `src` into a premultiplied image (null when unsupported or undecodable).
[[nodiscard]] QImage decode_image(const nve::image::ImageSource& src);

/// Destination and source rects of an image of `image` logical size drawn into `box` with
/// `NVE_IMAGE_FIT_*` `fit` (delegating to `nve::media_fit::compute_placement`); `false` when
/// nothing is visible.
[[nodiscard]] bool image_fit_rects(uint8_t fit, const QRectF& box, const QSizeF& image,
                                   QRectF& out_dst, QRectF& out_src) noexcept;

/// `image` recolored with `tint` (alpha kept), as for `nve.image.tint`.
[[nodiscard]] QImage tinted_image(const QImage& image, const QColor& tint);

/// Paints `image` into `box` with `fit` and `sampling`.
bool paint_image(QPainter& p, const QRectF& box, const QImage& image, uint8_t fit,
                 uint8_t sampling = NVE_IMAGE_SAMPLING_AUTO);

class NveQtImageCache {
 public:
  explicit NveQtImageCache(size_t max_entries = 64u);
  ~NveQtImageCache();

  NveQtImageCache(const NveQtImageCache&) = delete;
  NveQtImageCache& operator=(const NveQtImageCache&) = delete;

  /// Cached decode of `src` (implicitly shared; null when undecodable, which is not cached).
  [[nodiscard]] QImage get(const nve::image::ImageSource& src);
  /// Precomputed-key overload: avoids re-hashing `encoded` bytes or allocating on hits.
  [[nodiscard]] QImage get(const nve::image::ImageSource& src, std::string_view cache_key);

  void clear();
  [[nodiscard]] size_t size() const noexcept;
  [[nodiscard]] uint64_t hits() const noexcept { return hits_; }
  [[nodiscard]] uint64_t misses() const noexcept { return misses_; }

 private:
  static void evict_entry(uintptr_t user_handle, void* ctx);

  NveImageCache* cache_ = nullptr;
  uint64_t hits_ = 0u;
  uint64_t misses_ = 0u;
};

/// Realizing `QtPaintComponent` for `nve.image` nodes (shared by Qt Widgets & Qt Quick).
class QtImagePaintComponent final : public nve::qt::QtPaintComponent {
 public:
  explicit QtImagePaintComponent(size_t max_cache_entries = 64u) : cache_(max_cache_entries) {}

  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_IMAGE_KEY; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                     const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                     std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator,
                     bool full) override;

  bool paint(nve::qt::QtPaintContext& ctx, uint32_t node_id,
             const NveLayoutRect& content_rect) override;

  void attach_host(nve::qt::QtHost* host) noexcept override { host_ = host; }
  void clear() noexcept override;
  void prune_resources() noexcept override;

  [[nodiscard]] const NveQtImageCache& cache() const noexcept { return cache_; }
  [[nodiscard]] const nve::image::ImagePaintState::Entry* entry_for(uint32_t node_id) const noexcept {
    return state_.find(node_id);
  }
  [[nodiscard]] QImage resolved_image_for(uint32_t node_id) const;

 private:
  struct Resolved {
    QImage image;
    std::optional<uint32_t> tint;
  };

  static void on_drop(void* ctx, uint32_t node_id) noexcept;
  static void on_update(void* ctx, uint32_t node_id, const nve::image::ImagePaintState::Entry& entry,
                        nve::image::ChangeFlags changes);
  QImage resolve_entry(const nve::image::ImagePaintState::Entry& entry);

  nve::qt::QtHost* host_ = nullptr;
  nve::image::ImagePaintState state_;
  NveQtImageCache cache_;
  std::unordered_map<uint32_t, Resolved> resolved_;
};

/// Creates the `nve.image` `QtPaintComponent` plugin (shared by Qt Widgets & Qt Quick).
[[nodiscard]] std::unique_ptr<nve::qt::QtPaintComponent> make_image_paint_component();

}  // namespace nve::image_qt
