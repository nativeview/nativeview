#include "NveQtImageCache.hpp"

#include <nve/host/ascii.hpp>
#include <nve/host/urls.hpp>

#include <QByteArray>
#include <QString>

#include <algorithm>
#include <chrono>
#include <climits>

namespace nve::qt {

namespace {

uint64_t steady_now_ms() {
  using namespace std::chrono;
  return static_cast<uint64_t>(duration_cast<milliseconds>(steady_clock::now().time_since_epoch()).count());
}

QImage decode_url(std::string_view url) {
  QImage img;
  if (url.size() >= 11u && host::ascii_iequals(url.substr(0u, 11u), "data:image/")) {
    const size_t marker = url.find(";base64,");
    if (marker == std::string_view::npos || marker + 8u >= url.size()) return {};
    const std::string_view b64 = url.substr(marker + 8u);
    const QByteArray raw = QByteArray::fromBase64(QByteArray(b64.data(), static_cast<qsizetype>(b64.size())));
    if (raw.isEmpty() || !img.loadFromData(raw)) return {};
  } else if (const auto local = host::local_image_path(url)) {  // never a remote / UNC file
    const QByteArray raw(local->data(), static_cast<qsizetype>(local->size()));
    const QByteArray decoded = local->data() == url.data() ? raw : QByteArray::fromPercentEncoding(raw);
    const std::string_view path(decoded.constData(), static_cast<size_t>(decoded.size()));
    if (!host::local_decoded_path(path) || !img.load(QString::fromUtf8(decoded))) return {};
  } else {
    return {};  // remote URLs are not fetched by the desktop host
  }
  return img;
}

}  // namespace

QImage decode_image(const host::ImageSource& src) {
  QImage img;
  if (src.is_url()) {
    img = decode_url(src.url);
  } else if (src.encoded.empty() ||
             !img.loadFromData(src.encoded.data(), static_cast<int>(std::min<size_t>(src.encoded.size(), INT32_MAX)))) {
    return {};
  }
  return img.isNull() ? QImage() : img.convertToFormat(QImage::Format_RGBA8888_Premultiplied);
}

void NveQtImageCache::evict_entry(uintptr_t user_handle, void* ctx) {
  delete reinterpret_cast<QImage*>(user_handle);
  if (ctx != nullptr) {
    auto* count = static_cast<size_t*>(ctx);
    if (*count > 0u) --(*count);
  }
}

NveQtImageCache::NveQtImageCache(size_t max_entries) {
  const uint32_t cap = static_cast<uint32_t>(std::max<size_t>(1u, max_entries));
  cache_ = nve_image_cache_create(cap, 0u, &NveQtImageCache::evict_entry, &size_);
}

NveQtImageCache::~NveQtImageCache() {
  if (cache_ != nullptr) {
    nve_image_cache_destroy(cache_);
    cache_ = nullptr;
  }
}

QImage NveQtImageCache::get(const host::ImageSource& src) {
  if (cache_ == nullptr || (src.url.empty() && src.encoded.empty())) return {};
  const std::string key = host::image_cache_key(src);
  const auto* key_ptr = reinterpret_cast<const uint8_t*>(key.data());
  const uint64_t now_ms = steady_now_ms();
  NveImageLookupResult out{};
  const uint8_t status = nve_image_cache_lookup(cache_, key_ptr, key.size(), 0.0f, 0.0f, now_ms, &out);
  if (status == NVE_IMAGE_LOOKUP_HIT && out.user_handle != 0u) {
    ++hits_;
    return *reinterpret_cast<const QImage*>(out.user_handle);
  }
  ++misses_;
  QImage decoded = decode_image(src);
  if (decoded.isNull()) {
    if (status == NVE_IMAGE_LOOKUP_MISS) {
      nve_image_cache_cancel(cache_, key_ptr, key.size(), out.bucket, out.generation);
    }
    return {};
  }
  auto* heap = new QImage(decoded);
  const size_t byte_cost = static_cast<size_t>(std::max<qsizetype>(1, decoded.sizeInBytes()));
  const uint8_t ok = nve_image_cache_deliver(
      cache_,
      key_ptr,
      key.size(),
      out.bucket,
      out.generation,
      static_cast<uint32_t>(decoded.width()),
      static_cast<uint32_t>(decoded.height()),
      byte_cost,
      reinterpret_cast<uintptr_t>(heap),
      now_ms);
  if (ok != 0u) {
    ++size_;
  } else {
    delete heap;
  }
  return decoded;
}

void NveQtImageCache::clear() {
  if (cache_ != nullptr) {
    nve_image_cache_trim(cache_, 3u);  // MemoryPressureLevel::Critical
  }
}

}  // namespace nve::qt
