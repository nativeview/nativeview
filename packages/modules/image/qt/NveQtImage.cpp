// `nve.image` Qt 6 `PaintComponent` plugin (Qt Widgets + Qt Quick) and `NveQtImageCache`.
#include <nve/image/qt/image_paint_component.hpp>

#include "NveQtPaint.hpp"

#include <nve/host/ascii.hpp>
#include <nve/host/clock.hpp>
#include <nve/host/urls.hpp>
#include <nve/media_fit/placement.hpp>

#include <QByteArray>
#include <QString>

#include <algorithm>
#include <cmath>
#include <limits>

namespace nve::image_qt {

namespace {

QImage decode_url(std::string_view url) {
  QImage img;
  if (url.size() >= 11u && host::ascii_iequals(url.substr(0u, 11u), "data:image/")) {
    const size_t marker = url.find(";base64,");
    if (marker == std::string_view::npos || marker + 8u >= url.size()) return {};
    const std::string_view b64 = url.substr(marker + 8u);
    const QByteArray raw =
        QByteArray::fromBase64(QByteArray(b64.data(), static_cast<qsizetype>(b64.size())));
    if (raw.isEmpty() || !img.loadFromData(raw)) return {};
  } else if (const auto local = host::local_image_path(url)) {  // never a remote / UNC file
    const QByteArray raw(local->data(), static_cast<qsizetype>(local->size()));
    const QByteArray decoded =
        local->data() == url.data() ? raw : QByteArray::fromPercentEncoding(raw);
    const std::string_view path(decoded.constData(), static_cast<size_t>(decoded.size()));
    if (!host::local_decoded_path(path) || !img.load(QString::fromUtf8(decoded))) return {};
  } else {
    return {};  // remote URLs are not fetched by the desktop host
  }
  return img;
}

}  // namespace

QImage decode_image(const nve::image::ImageSource& src) {
  QImage img;
  if (src.is_url()) {
    img = decode_url(src.url);
  } else if (src.encoded.empty() ||
             !img.loadFromData(src.encoded.data(),
                               static_cast<int>(std::min<size_t>(
                                   src.encoded.size(),
                                   static_cast<size_t>(std::numeric_limits<int>::max()))))) {
    return {};
  }
  return img.isNull() ? QImage() : img.convertToFormat(QImage::Format_RGBA8888_Premultiplied);
}

bool image_fit_rects(uint8_t fit, const QRectF& box, const QSizeF& image, QRectF& out_dst,
                     QRectF& out_src) noexcept {
  if (!std::isfinite(image.width()) || !std::isfinite(image.height()) || image.width() <= 0.0 ||
      image.height() <= 0.0) {
    return false;
  }
  const uint32_t iw = static_cast<uint32_t>(std::max(1.0, std::round(image.width())));
  const uint32_t ih = static_cast<uint32_t>(std::max(1.0, std::round(image.height())));
  const auto placed = nve::media_fit::compute_placement(
      static_cast<float>(box.x()), static_cast<float>(box.y()), static_cast<float>(box.width()),
      static_cast<float>(box.height()), iw, ih, fit);
  if (!placed) return false;
  out_dst = QRectF(placed->dst_x, placed->dst_y, placed->dst_w, placed->dst_h);
  out_src = QRectF(placed->src_x, placed->src_y, placed->src_w, placed->src_h);
  return true;
}

QImage tinted_image(const QImage& image, const QColor& tint) {
  QImage out = image.convertToFormat(QImage::Format_ARGB32_Premultiplied);
  QPainter p(&out);
  p.setCompositionMode(QPainter::CompositionMode_SourceIn);
  p.fillRect(out.rect(), tint);
  return out;
}

bool paint_image(QPainter& p, const QRectF& box, const QImage& image, uint8_t fit,
                 uint8_t sampling) {
  if (image.isNull()) return false;
  const qreal dpr = image.devicePixelRatio() > 0.0 ? image.devicePixelRatio() : 1.0;
  QRectF dst;
  QRectF src;
  if (!image_fit_rects(fit, box, QSizeF(image.size()) / dpr, dst, src)) return false;
  src = QRectF(src.topLeft() * dpr, src.size() * dpr);
  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setRenderHint(QPainter::SmoothPixmapTransform, sampling != NVE_IMAGE_SAMPLING_NEAREST);
  p.drawImage(dst, image, src);
  p.restore();
  return true;
}

// -----------------------------------------------------------------------------
// NveQtImageCache
// -----------------------------------------------------------------------------

void NveQtImageCache::evict_entry(uintptr_t user_handle, void* ctx) {
  delete reinterpret_cast<QImage*>(user_handle);
  if (ctx != nullptr) {
    auto* count = static_cast<size_t*>(ctx);
    if (*count > 0u) --(*count);
  }
}

NveQtImageCache::NveQtImageCache(size_t max_entries) {
  const uint32_t cap = static_cast<uint32_t>(std::max<size_t>(1u, max_entries));
  cache_ = nve_image_cache_create(cap, SIZE_MAX, &NveQtImageCache::evict_entry, &size_);
}

NveQtImageCache::~NveQtImageCache() {
  if (cache_ != nullptr) {
    nve_image_cache_destroy(cache_);
    cache_ = nullptr;
  }
}

QImage NveQtImageCache::get(const nve::image::ImageSource& src) {
  if (cache_ == nullptr || (src.url.empty() && src.encoded.empty())) return {};
  const std::string key = nve::image::image_cache_key(src);
  const auto* key_ptr = reinterpret_cast<const uint8_t*>(key.data());
  const uint64_t now_ms = host::steady_now_ms();
  NveImageLookupResult out{};
  const uint8_t status =
      nve_image_cache_lookup(cache_, key_ptr, key.size(), 0.0f, 0.0f, now_ms, &out);
  if (status == NVE_IMAGE_LOOKUP_HIT && out.user_handle != 0u) {
    ++hits_;
    return *reinterpret_cast<const QImage*>(out.user_handle);
  }
  if (status == NVE_IMAGE_LOOKUP_INVALID || status == NVE_IMAGE_LOOKUP_FAILED_BACKOFF) {
    return {};
  }
  ++misses_;
  QImage decoded = decode_image(src);
  if (decoded.isNull()) {
    nve_image_cache_fail(cache_, key_ptr, key.size(), out.bucket, out.generation, now_ms);
    return {};
  }
  auto* heap = new QImage(decoded);
  const size_t byte_cost = static_cast<size_t>(std::max<qsizetype>(1, decoded.sizeInBytes()));
  const uint8_t ok = nve_image_cache_deliver(
      cache_, key_ptr, key.size(), out.bucket, out.generation, static_cast<uint32_t>(decoded.width()),
      static_cast<uint32_t>(decoded.height()), byte_cost, reinterpret_cast<uintptr_t>(heap), now_ms);
  if (ok != 0u) {
    ++size_;
  } else {
    delete heap;
  }
  return decoded;
}

void NveQtImageCache::clear() {
  if (cache_ != nullptr) {
    nve_image_cache_trim(cache_, NVE_MEMORY_PRESSURE_CRITICAL);
  }
}

// -----------------------------------------------------------------------------
// QtImagePaintComponent
// -----------------------------------------------------------------------------

void QtImagePaintComponent::on_drop(void* ctx, uint32_t node_id) noexcept {
  static_cast<QtImagePaintComponent*>(ctx)->resolved_.erase(node_id);
}

QImage QtImagePaintComponent::resolve_entry(const nve::image::ImagePaintState::Entry& entry) {
  if (entry.empty()) return {};
  QImage img = cache_.get(entry.source_view());
  if (!img.isNull() && entry.tint.has_value()) {
    img = tinted_image(img, nve::qt::qcolor(*entry.tint));
  }
  return img;
}

void QtImagePaintComponent::on_update(void* ctx, uint32_t node_id,
                                      const nve::image::ImagePaintState::Entry& entry,
                                      bool source_changed, bool) {
  auto* self = static_cast<QtImagePaintComponent*>(ctx);
  auto it = self->resolved_.find(node_id);
  const bool need_decode = source_changed || it == self->resolved_.end() || it->second.tint != entry.tint;
  if (!need_decode) return;
  self->resolved_[node_id] = Resolved{self->resolve_entry(entry), entry.tint};
}

void QtImagePaintComponent::prepare_batch(const host::SceneReader& scene, const host::SceneTables&,
                                          const host::TableReader& table,
                                          std::span<const uint32_t> dirty_owners,
                                          std::span<const uint32_t> detached_owners,
                                          std::span<const uint32_t> resource_dirty_owners,
                                          host::ResourceBinder& binder,
                                          host::ResourceLookup resources,
                                          host::PaintInvalidator invalidator, bool full) {
  state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                       resources, invalidator, full, &QtImagePaintComponent::on_drop, this,
                       &QtImagePaintComponent::on_update, this);
}

bool QtImagePaintComponent::paint(nve::qt::QtPaintContext& ctx, uint32_t node_id,
                                  const NveLayoutRect& content_rect) {
  if (ctx.painter == nullptr) return false;
  const auto* entry = state_.find(node_id);
  if (entry == nullptr || entry->empty()) return false;
  auto it = resolved_.find(node_id);
  if (it == resolved_.end()) {
    it = resolved_.emplace(node_id, Resolved{resolve_entry(*entry), entry->tint}).first;
  }
  return paint_image(*ctx.painter,
                     QRectF(content_rect.x, content_rect.y, content_rect.width, content_rect.height),
                     it->second.image, entry->fit, entry->sampling);
}

QImage QtImagePaintComponent::resolved_image_for(uint32_t node_id) const {
  const auto it = resolved_.find(node_id);
  return it == resolved_.end() ? QImage() : it->second.image;
}

void QtImagePaintComponent::clear() noexcept {
  resolved_.clear();
  state_.clear();
  cache_.clear();
}

void QtImagePaintComponent::prune_resources() noexcept {
  resolved_.clear();
  cache_.clear();
}

std::unique_ptr<nve::qt::QtPaintComponent> make_image_paint_component() {
  return std::make_unique<QtImagePaintComponent>();
}

}  // namespace nve::image_qt
