#include "NveGtkInternal.hpp"

#include <nve/host/image_cache_abi.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <string>
#include <utility>

namespace nve::gtk {

namespace {

using host::ascii_starts_with_ci;

GdkTexture* decode_bytes(std::span<const uint8_t> data) {
  GError* err = nullptr;
  GBytes* bytes = g_bytes_new(data.data(), data.size());
  GdkTexture* tex = gdk_texture_new_from_bytes(bytes, &err);
  g_bytes_unref(bytes);
  g_clear_error(&err);
  return tex;
}

GdkTexture* decode_url(std::string_view uri) {
  if (uri.empty()) {
    return nullptr;
  }

  GError* err = nullptr;
  GdkTexture* tex = nullptr;

  if (ascii_starts_with_ci(uri, "data:image/")) {
    const size_t marker = uri.find(";base64,");
    if (marker == std::string_view::npos) {
      return nullptr;
    }
    const std::string b64(uri.substr(marker + 8u));
    if (b64.empty()) {
      return nullptr;
    }
    gsize decoded_len = 0;
    guchar* decoded = g_base64_decode(b64.c_str(), &decoded_len);
    if (decoded == nullptr || decoded_len == 0) {
      g_free(decoded);
      return nullptr;
    }
    GBytes* bytes = g_bytes_new_take(decoded, decoded_len);
    tex = gdk_texture_new_from_bytes(bytes, &err);
    g_bytes_unref(bytes);
  } else if (const auto local = host::local_image_path(uri)) {  // never a remote / UNC file
    gchar* filename = nullptr;
    if (ascii_starts_with_ci(uri, "file:")) {  // percent-decoded by GLib
      const std::string uri_str(uri);
      filename = g_filename_from_uri(uri_str.c_str(), nullptr, &err);
      g_clear_error(&err);
    }
    const std::string path = filename != nullptr ? std::string(filename) : std::string(*local);
    g_free(filename);
    // GLib decoded the URL: the decoded path must still be local (never `//host/...`).
    if (host::local_decoded_path(path)) tex = gdk_texture_new_from_filename(path.c_str(), &err);
  }

  if (err != nullptr) {
    g_clear_error(&err);
  }
  return tex;
}

} // namespace

// -----------------------------------------------------------------------------
// GtkTextureLruCache (backed by `nve_image_cache_*` C ABI)
// -----------------------------------------------------------------------------

void GtkTextureLruCache::evict_texture(uintptr_t handle, void* ctx) noexcept {
  if (handle != 0u) {
    g_object_unref(reinterpret_cast<GdkTexture*>(handle));
  }
  if (auto* self = static_cast<GtkTextureLruCache*>(ctx); self != nullptr && self->size_ > 0u) {
    --self->size_;
  }
}

GtkTextureLruCache::GtkTextureLruCache(size_t max_entries)
    : max_entries_(std::max<size_t>(1u, max_entries)) {
  cache_ = nve_image_cache_create(
      static_cast<uint32_t>(max_entries_),
      SIZE_MAX,
      &GtkTextureLruCache::evict_texture,
      this);
}

GtkTextureLruCache::~GtkTextureLruCache() {
  if (cache_ != nullptr) {
    nve_image_cache_destroy(static_cast<NveImageCache*>(cache_));
    cache_ = nullptr;
  }
}

GdkTexture* GtkTextureLruCache::get(const host::ImageSource& src) {
  if ((src.url.empty() && src.encoded.empty()) || cache_ == nullptr) {
    return nullptr;
  }
  const std::string key = host::image_cache_key(src);
  const auto* key_ptr = reinterpret_cast<const uint8_t*>(key.data());
  const uint64_t now_ms = static_cast<uint64_t>(
      std::chrono::duration_cast<std::chrono::milliseconds>(
          std::chrono::steady_clock::now().time_since_epoch())
          .count());
  auto* c = static_cast<NveImageCache*>(cache_);

  NveImageLookupResult res{};
  const uint8_t status = nve_image_cache_lookup(c, key_ptr, key.size(), 0.0f, 0.0f, now_ms, &res);
  if (status == NVE_IMAGE_LOOKUP_HIT && res.user_handle != 0u) {
    ++hits_;
    return reinterpret_cast<GdkTexture*>(res.user_handle);
  }
  if (status == NVE_IMAGE_LOOKUP_INVALID || status == NVE_IMAGE_LOOKUP_FAILED_BACKOFF) {
    return nullptr;
  }

  ++misses_;
  GdkTexture* decoded = src.is_url() ? decode_url(src.url) : decode_bytes(src.encoded);
  if (decoded == nullptr) {
    nve_image_cache_fail(c, key_ptr, key.size(), res.bucket, res.generation, now_ms);
    return nullptr;
  }

  const uint32_t w = static_cast<uint32_t>(std::max(0, gdk_texture_get_width(decoded)));
  const uint32_t h = static_cast<uint32_t>(std::max(0, gdk_texture_get_height(decoded)));
  const size_t bytes = std::max<size_t>(1u, static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
  const uint8_t inserted = nve_image_cache_deliver(
      c,
      key_ptr,
      key.size(),
      res.bucket,
      res.generation,
      w,
      h,
      bytes,
      reinterpret_cast<uintptr_t>(decoded),
      now_ms);
  if (inserted != 0u) {
    ++size_;
    return decoded;
  }
  g_object_unref(decoded);
  return nullptr;
}

void GtkTextureLruCache::clear() {
  if (cache_ != nullptr) {
    nve_image_cache_trim(static_cast<NveImageCache*>(cache_), NVE_MEMORY_PRESSURE_CRITICAL);
  }
  size_ = 0u;
}

}  // namespace nve::gtk
