// RAII scope-exit cancel guard for synchronous `nv_image_cache_lookup` -> `deliver`/`fail` paths.
#pragma once

#include "nv/image/image_cache_abi.h"

#include <cstddef>
#include <cstdint>

namespace nv::image {

/// Cancels an in-flight `NvImageCache` slot if the scope exits abnormally (e.g. an allocation
/// throws during decode) before `deliver` or `fail` settles it.
struct InFlightCancelGuard {
  NvImageCache* cache = nullptr;
  const uint8_t* key_ptr = nullptr;
  size_t key_len = 0u;
  uint16_t bucket = 0u;
  uint32_t generation = 0u;
  bool active = true;

  InFlightCancelGuard(NvImageCache* c, const uint8_t* ptr, size_t len, uint16_t b,
                      uint32_t gen) noexcept
      : cache(c), key_ptr(ptr), key_len(len), bucket(b), generation(gen), active(true) {}
  InFlightCancelGuard(const InFlightCancelGuard&) = delete;
  InFlightCancelGuard& operator=(const InFlightCancelGuard&) = delete;

  ~InFlightCancelGuard() noexcept {
    if (active && cache != nullptr) {
      nv_image_cache_cancel(cache, key_ptr, key_len, bucket, generation);
    }
  }

  void disarm() noexcept { active = false; }
};

}  // namespace nv::image
