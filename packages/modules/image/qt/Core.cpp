// `nv.image` Qt 6 `PaintComponent` plugin (Qt Widgets + Qt Quick) and `NvQtImageCache`.
#include <nv/image/qt/paint_component.hpp>

#include <nv/qt/host.hpp>
#include <nv/qt/paint.hpp>

#include <nv/assets/file.hpp>
#include <nv/host/clock.hpp>
#include <nv/host/urls.hpp>
#include <nv/image/cache_guard.hpp>
#include <nv/media_fit/placement.hpp>

#include <QByteArray>
#include <QString>

#include <algorithm>
#include <cmath>
#include <limits>
#include <string>

namespace nv::image_qt {

namespace {

QImage decode_url(std::string_view url) {
  QImage img;
  // `asset://<rel>`: `<exe dir>/assets` under the shared nativeview-assets policy.
  if (const auto asset = nv::assets::read(url); asset.status != NV_ASSET_NOT_HANDLED) {
    const auto* data = reinterpret_cast<const char*>(asset.bytes.data());
    if (!asset.ok() || asset.bytes.empty() ||
        !img.loadFromData(QByteArray::fromRawData(data, static_cast<qsizetype>(asset.bytes.size())))) {
      return {};
    }
  } else if (const auto b64 = nv::image::extract_base64_data_uri(url)) {
    const QByteArray raw = QByteArray::fromBase64(
        QByteArray::fromRawData(b64->data(), static_cast<qsizetype>(b64->size())));
    if (raw.isEmpty() || !img.loadFromData(raw)) return {};
  } else if (const auto local = host::local_file_path(url)) {  // never a remote / UNC file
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

QImage decode_image(const nv::image::ImageSource& src) {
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

bool image_fit_rects(const nv::media_fit::Framing& framing, const QRectF& box, const QSizeF& image, QRectF& out_dst,
                     QRectF& out_src) noexcept {
  constexpr double kMaxDim = static_cast<double>(std::numeric_limits<uint32_t>::max());
  constexpr double kMaxFloat = static_cast<double>(std::numeric_limits<float>::max());
  if (!std::isfinite(box.x()) || !std::isfinite(box.y()) || !std::isfinite(box.width()) ||
      !std::isfinite(box.height()) || !std::isfinite(image.width()) ||
      !std::isfinite(image.height()) || box.width() <= 0.0 || box.height() <= 0.0 ||
      std::abs(box.x()) > kMaxFloat || std::abs(box.y()) > kMaxFloat ||
      box.width() > kMaxFloat || box.height() > kMaxFloat ||
      image.width() <= 0.0 || image.height() <= 0.0 ||
      image.width() > kMaxDim || image.height() > kMaxDim) {
    return false;
  }
  const auto placed = nv::media_fit::compute_placement(
      static_cast<float>(box.x()), static_cast<float>(box.y()), static_cast<float>(box.width()),
      static_cast<float>(box.height()), static_cast<float>(image.width()),
      static_cast<float>(image.height()), framing);
  if (!placed) return false;
  out_dst = QRectF(placed->dst_x, placed->dst_y, placed->dst_w, placed->dst_h);
  out_src = QRectF(placed->src_x, placed->src_y, placed->src_w, placed->src_h);
  return true;
}

QImage tinted_image(const QImage& image, const QColor& tint) {
  if (image.isNull() || image.width() <= 0 || image.height() <= 0) return {};
  QImage out = image.convertToFormat(QImage::Format_ARGB32_Premultiplied);
  QPainter p(&out);
  if (!p.isActive()) return {};
  p.setCompositionMode(QPainter::CompositionMode_SourceIn);
  p.fillRect(out.rect(), tint);
  return out;
}

bool paint_image(QPainter& p, const QRectF& box, const QImage& image,
                 const nv::media_fit::Framing& framing, uint8_t sampling) {
  if (!p.isActive() || image.isNull() || image.width() <= 0 || image.height() <= 0) return false;
  if (!std::isfinite(box.x()) || !std::isfinite(box.y()) || !std::isfinite(box.width()) ||
      !std::isfinite(box.height()) || box.width() <= 0.0 || box.height() <= 0.0) {
    return false;
  }
  const qreal raw_dpr = image.devicePixelRatio();
  const qreal dpr = (std::isfinite(raw_dpr) && raw_dpr > 0.0) ? raw_dpr : 1.0;
  const double bx = box.x() * dpr;
  const double by = box.y() * dpr;
  const double bw = box.width() * dpr;
  const double bh = box.height() * dpr;
  constexpr double kMaxFloat = static_cast<double>(std::numeric_limits<float>::max());
  if (!std::isfinite(bx) || !std::isfinite(by) || !std::isfinite(bw) || !std::isfinite(bh) ||
      bw <= 0.0 || bh <= 0.0 || std::abs(bx) > kMaxFloat || std::abs(by) > kMaxFloat ||
      bw > kMaxFloat || bh > kMaxFloat) {
    return false;
  }
  // Compute placement directly in pixel space so odd sizes at dpr > 1 (e.g. 3x3 @ 2x) never round
  // logical dimensions or overshoot `[0, image.width()] x [0, image.height()]`.
  const auto placed = nv::media_fit::compute_placement(
      static_cast<float>(bx), static_cast<float>(by), static_cast<float>(bw),
      static_cast<float>(bh), static_cast<float>(image.width()),
      static_cast<float>(image.height()), framing);
  if (!placed) return false;
  const QRectF dst(static_cast<qreal>(placed->dst_x) / dpr,
                   static_cast<qreal>(placed->dst_y) / dpr,
                   static_cast<qreal>(placed->dst_w) / dpr,
                   static_cast<qreal>(placed->dst_h) / dpr);
  const QRectF src(placed->src_x, placed->src_y, placed->src_w, placed->src_h);
  struct PainterSaveGuard {
    QPainter& painter;
    explicit PainterSaveGuard(QPainter& pt) : painter(pt) { painter.save(); }
    ~PainterSaveGuard() { painter.restore(); }
    PainterSaveGuard(const PainterSaveGuard&) = delete;
    PainterSaveGuard& operator=(const PainterSaveGuard&) = delete;
  } guard(p);
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setRenderHint(QPainter::SmoothPixmapTransform, sampling != NV_IMAGE_SAMPLING_NEAREST);
  p.drawImage(dst, image, src);
  return true;
}

// -----------------------------------------------------------------------------
// NvQtImageCache
// -----------------------------------------------------------------------------

void NvQtImageCache::evict_entry(uintptr_t user_handle, void*) {
  delete reinterpret_cast<QImage*>(user_handle);
}

NvQtImageCache::NvQtImageCache(size_t max_entries) {
  const uint32_t cap = static_cast<uint32_t>(std::max<size_t>(1u, max_entries));
  cache_ = nv_image_cache_create(cap, SIZE_MAX, &NvQtImageCache::evict_entry, nullptr);
}

NvQtImageCache::~NvQtImageCache() {
  if (cache_ != nullptr) {
    nv_image_cache_destroy(cache_);
    cache_ = nullptr;
  }
}

size_t NvQtImageCache::size() const noexcept {
  if (cache_ == nullptr) return 0u;
  size_t entries = 0u;
  return nv_image_cache_stats(cache_, &entries, nullptr) != 0u ? entries : 0u;
}

QImage NvQtImageCache::get(const nv::image::ImageSource& src) {
  if (src.url.empty() && src.encoded.empty()) return {};
  if (src.is_url()) return get(src, src.url);
  const std::string key = nv::image::image_cache_key(src);
  return get(src, key);
}

QImage NvQtImageCache::get(const nv::image::ImageSource& src, std::string_view cache_key) {
  if (cache_ == nullptr || cache_key.empty() || (src.url.empty() && src.encoded.empty())) {
    return {};
  }
  const auto* key_ptr = reinterpret_cast<const uint8_t*>(cache_key.data());
  const uint64_t now_ms = host::steady_now_ms();
  NvImageLookupResult out{};
  const uint8_t status =
      nv_image_cache_lookup(cache_, key_ptr, cache_key.size(), 0.0f, 0.0f, now_ms, &out);
  if (status == NV_IMAGE_LOOKUP_HIT && out.user_handle != 0u) {
    ++hits_;
    return *reinterpret_cast<const QImage*>(out.user_handle);
  }
  if (status != NV_IMAGE_LOOKUP_MISS) return {};

  ++misses_;
  nv::image::InFlightCancelGuard cancel_guard(cache_, key_ptr, cache_key.size(), out.bucket,
                                               out.generation);
  QImage decoded = decode_image(src);
  if (decoded.isNull()) {
    cancel_guard.disarm();
    nv_image_cache_fail(cache_, key_ptr, cache_key.size(), out.bucket, out.generation, now_ms);
    return {};
  }
  auto* heap = new QImage(decoded);
  const size_t byte_cost = static_cast<size_t>(std::max<qsizetype>(1, decoded.sizeInBytes()));
  const uint8_t ok = nv_image_cache_deliver(
      cache_, key_ptr, cache_key.size(), out.bucket, out.generation,
      static_cast<uint32_t>(decoded.width()), static_cast<uint32_t>(decoded.height()), byte_cost,
      reinterpret_cast<uintptr_t>(heap), now_ms);
  cancel_guard.disarm();
  if (ok == 0u) delete heap;
  return decoded;
}

void NvQtImageCache::clear() {
  if (cache_ != nullptr) {
    nv_image_cache_trim(cache_, NV_MEMORY_PRESSURE_CRITICAL);
  }
}

// -----------------------------------------------------------------------------
// QtImagePaintComponent
// -----------------------------------------------------------------------------

void QtImagePaintComponent::on_drop(void* ctx, uint32_t node_id) noexcept {
  static_cast<QtImagePaintComponent*>(ctx)->resolved_.erase(node_id);
}

QImage QtImagePaintComponent::resolve_entry(const nv::image::ImagePaintState::Entry& entry) {
  if (entry.empty()) return {};
  QImage img = cache_.get(entry.source_view(), entry.cache_key_view());
  if (!img.isNull() && entry.tint.has_value()) {
    img = tinted_image(img, nv::qt::qcolor(*entry.tint));
  }
  return img;
}

void QtImagePaintComponent::on_update(void* ctx, uint32_t node_id,
                                      const nv::image::ImagePaintState::Entry& entry,
                                      nv::image::ChangeFlags changes) {
  auto* self = static_cast<QtImagePaintComponent*>(ctx);
  auto it = self->resolved_.find(node_id);
  const bool need_decode =
      nv::image::has_change(changes,
                             nv::image::ChangeFlags::Source | nv::image::ChangeFlags::Tint) ||
      it == self->resolved_.end();
  if (!need_decode) return;
  self->resolved_[node_id] = Resolved{self->resolve_entry(entry), entry.tint};
}

void QtImagePaintComponent::prepare_batch(const host::SceneReader& scene,
                                          const host::SceneTables& tables,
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
  if (host_ == nullptr) return;
  const auto sync_a11y = [&](uint32_t nid) {
    const auto* entry = state_.find(nid);
    if (entry == nullptr) return;
    const uint32_t idx = host::node_index(nid);
    if (!scene.is_live(idx) || scene.node_id(idx) != nid) return;
    const bool has_explicit_role =
        tables.accessibility.has(idx) &&
        tables.accessibility.at(idx).opt_u32(NV_TABLE_ACCESSIBILITY_ROLE).has_value();
    const bool has_explicit_label =
        tables.accessibility.has(idx) &&
        !tables.accessibility.at(idx).str(NV_TABLE_ACCESSIBILITY_LABEL, scene).empty();
    host_->update_native_semantics(nid, [&](nv::qt::NodeSemantics& s) {
      if (!has_explicit_role) s.role = QAccessible::Graphic;
      if (!has_explicit_label) s.label = QString::fromUtf8(entry->alt.data(), static_cast<qsizetype>(entry->alt.size()));
    });
  };
  if (full) {
    for (uint32_t r = 0u, n = table.row_count(); r < n; ++r) {
      if (const auto idx = table.owner(r)) {
        if (scene.is_live(*idx)) sync_a11y(scene.node_id(*idx));
      }
    }
  } else {
    for (const uint32_t nid : dirty_owners) sync_a11y(nid);
  }
}

bool QtImagePaintComponent::paint(nv::qt::QtPaintContext& ctx, uint32_t node_id,
                                  const NvLayoutRect& content_rect) {
  if (ctx.painter == nullptr) return false;
  const auto* entry = state_.find(node_id);
  if (entry == nullptr || entry->empty()) return false;
  auto it = resolved_.find(node_id);
  if (it == resolved_.end()) {
    it = resolved_.emplace(node_id, Resolved{resolve_entry(*entry), entry->tint}).first;
  }
  return paint_image(*ctx.painter,
                     QRectF(content_rect.x, content_rect.y, content_rect.width, content_rect.height),
                     it->second.image, entry->framing, entry->sampling);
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

void NvQtImageCache::trim_memory(NvMemoryPressureLevel level) noexcept {
  if (cache_ != nullptr) {
    (void)nv_image_cache_trim(cache_, static_cast<uint8_t>(level));
  }
}

void QtImagePaintComponent::prune_resources() noexcept {
  resolved_.clear();
  cache_.clear();
}

void QtImagePaintComponent::on_memory_pressure(NvMemoryPressureLevel level) noexcept {
  if (level >= NV_MEMORY_PRESSURE_BACKGROUND) resolved_.clear();
  cache_.trim_memory(level);
}

std::unique_ptr<nv::qt::QtPaintComponent> make_image_paint_component() {
  return std::make_unique<QtImagePaintComponent>();
}

}  // namespace nv::image_qt
