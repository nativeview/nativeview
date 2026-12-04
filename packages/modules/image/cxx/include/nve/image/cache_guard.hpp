// RAII scope-exit cancel guard for synchronous `nve_image_cache_lookup` -> `deliver`/`fail` paths.
#pragma once

#include "nve/image/image_cache_abi.h"

#include <cstddef>
#include <cstdint>

namespace nve::image {

/// Cancels an in-flight `NveImageCache` slot if the scope exits abnormally (e.g. an allocation
/// throws during decode) before `deliver` or `fail` settles it.
struct InFlightCancelGuard {
  NveImageCache* cache = nullptr;
  const uint8_t* key_ptr = nullptr;
  size_t key_len = 0u;
  uint16_t bucket = 0u;
  uint32_t generation = 0u;
  bool active = true;

  InFlightCancelGuard(NveImageCache* c, const uint8_t* ptr, size_t len, uint16_t b,
                      uint32_t gen) noexcept
      : cache(c), key_ptr(ptr), key_len(len), bucket(b), generation(gen), active(true) {}
  InFlightCancelGuard(const InFlightCancelGuard&) = delete;
  InFlightCancelGuard& operator=(const InFlightCancelGuard&) = delete;

  ~InFlightCancelGuard() noexcept {
    if (active && cache != nullptr) {
      nve_image_cache_cancel(cache, key_ptr, key_len, bucket, generation);
    }
  }

  void disarm() noexcept { active = false; }
};

}  // namespace nve::image
