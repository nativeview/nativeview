// RAII scope-exit cancel guard and shared lookup/decode/deliver flow for `NvImageCache`.
#pragma once

#include <nv/host/clock.hpp>
#include <nv/image/cache_abi.h>
#include <nv/image/source.hpp>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <string_view>
#include <utility>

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

/// Decoded image payload returned by a platform decoder to `lookup_or_decode_cached`.
template <class Result>
struct DecodedImage {
  Result value{};
  uintptr_t handle = 0u;
  uint32_t width = 0u;
  uint32_t height = 0u;
  size_t bytes = 1u;
  bool ok = false;
};

/// Shared synchronous `NvImageCache` lookup -> decode -> deliver/fail bridge parameterized on
/// platform `Traits` (`from_handle`, `decode`, `on_reject`), used by GTK and Qt image caches.
template <class Traits, class Source>
inline auto lookup_or_decode_cached(NvImageCache* cache, const Source& src, std::string_view cache_key, uint64_t& hits,
                                    uint64_t& misses) {
  using Result = decltype(Traits::from_handle(uintptr_t{0u}));
  if ((src.url.empty() && src.encoded.empty()) || cache == nullptr || cache_key.empty()) return Result{};
  const auto* key_ptr = reinterpret_cast<const uint8_t*>(cache_key.data());
  const uint64_t now_ms = host::steady_now_ms();
  NvImageLookupResult res{};
  const uint8_t status = nv_image_cache_lookup(cache, key_ptr, cache_key.size(), 0.0f, 0.0f, now_ms, &res);
  if (status == NV_IMAGE_LOOKUP_HIT && res.user_handle != 0u) {
    ++hits;
    return Traits::from_handle(res.user_handle);
  }
  if (status != NV_IMAGE_LOOKUP_MISS) return Result{};

  ++misses;
  InFlightCancelGuard cancel_guard(cache, key_ptr, cache_key.size(), res.bucket, res.generation);
  DecodedImage<Result> dec = Traits::decode(src);
  if (!dec.ok) {
    cancel_guard.disarm();
    nv_image_cache_fail(cache, key_ptr, cache_key.size(), res.bucket, res.generation, now_ms);
    return Result{};
  }
  const uint8_t delivered = nv_image_cache_deliver(
      cache, key_ptr, cache_key.size(), res.bucket, res.generation, dec.width, dec.height,
      std::max<size_t>(1u, dec.bytes), dec.handle, now_ms);
  cancel_guard.disarm();
  if (delivered != 0u) return std::move(dec.value);
  return Traits::on_reject(dec.handle, std::move(dec.value));
}

/// Resolves `src`'s cache key (using `src.url` directly for URLs) and delegates to `lookup_or_decode_cached`.
template <class Traits>
inline auto lookup_or_decode_source(NvImageCache* cache, const ImageSource& src, uint64_t& hits, uint64_t& misses) {
  using Result = decltype(Traits::from_handle(uintptr_t{0u}));
  if (src.url.empty() && src.encoded.empty()) return Result{};
  if (src.is_url()) return lookup_or_decode_cached<Traits>(cache, src, src.url, hits, misses);
  const std::string key = image_cache_key(src);
  return lookup_or_decode_cached<Traits>(cache, src, key, hits, misses);
}

}  // namespace nv::image
