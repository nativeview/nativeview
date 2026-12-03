// Thin `QImage` host adapter backed by the shared Rust `nve_image_cache_*` C ABI (`nve-resources`).
#pragma once

#include <nve/host/core_resources.hpp>
#include <nve/host/image_cache_abi.h>

#include <QImage>

#include <cstddef>
#include <cstdint>

namespace nve::qt {

/// Decodes `src` into a premultiplied image (null when unsupported or undecodable).
[[nodiscard]] QImage decode_image(const host::ImageSource& src);

class NveQtImageCache {
 public:
  explicit NveQtImageCache(size_t max_entries = 64u);
  ~NveQtImageCache();

  NveQtImageCache(const NveQtImageCache&) = delete;
  NveQtImageCache& operator=(const NveQtImageCache&) = delete;

  /// Cached decode of `src` (implicitly shared; null when undecodable, which is not cached).
  [[nodiscard]] QImage get(const host::ImageSource& src);

  void clear();
  [[nodiscard]] size_t size() const noexcept { return size_; }
  [[nodiscard]] uint64_t hits() const noexcept { return hits_; }
  [[nodiscard]] uint64_t misses() const noexcept { return misses_; }

 private:
  static void evict_entry(uintptr_t user_handle, void* ctx);

  NveImageCache* cache_ = nullptr;
  size_t size_ = 0u;
  uint64_t hits_ = 0u;
  uint64_t misses_ = 0u;
};

}  // namespace nve::qt
