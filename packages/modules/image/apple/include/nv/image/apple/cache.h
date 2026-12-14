#pragma once

#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSImage NvPlatformImage;
typedef NSView NvPlatformImageView;
#else
#import <UIKit/UIKit.h>
typedef UIImage NvPlatformImage;
typedef UIImageView NvPlatformImageView;
#endif

#include <nv/generated/nv_abi.generated.h>
#include <nv/media_fit/placement.hpp>

struct NvAppleImageCacheCore;

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <span>
#include <string>
#include <string_view>

namespace nv::image::apple {

uint32_t parse_image_fit(std::string_view raw) noexcept;
void apply_image_fit(NvPlatformImageView * _Nullable image_view, uint32_t fit, float border_radius,
                     CGSize box_size = CGSizeZero);
uint16_t quantize_image_bucket(uint32_t px) noexcept;
uint16_t compute_image_target_bucket(CGSize natural_size, CGSize target_size_px, uint32_t fit) noexcept;

/// Thin C++/ObjC++ wrapper over the shared ARC Objective-C `NvAppleImageCacheCore`.
class AppleImageCache {
 public:
  explicit AppleImageCache(size_t max_entries = 128u, size_t max_bytes = 0u, std::function<void()> decode_gate = {});
  ~AppleImageCache();
  AppleImageCache(const AppleImageCache &) = delete;
  AppleImageCache &operator=(const AppleImageCache &) = delete;

  NvPlatformImage * _Nullable image_for_source(std::string_view src);
  NvPlatformImage * _Nullable lookup_or_load_source(
      std::string_view src, CGSize target_size_px, uint32_t fit, bool async_allowed,
      void (^ _Nullable on_ready)(NvPlatformImage * _Nullable image));
  NvPlatformImage * _Nullable lookup_or_load_source_scaled(
      std::string_view src, CGSize target_size_px, uint32_t fit, float resize_multiplier, bool async_allowed,
      void (^ _Nullable on_ready)(NvPlatformImage * _Nullable image));
  void prefetch_source(std::string_view src, CGSize target_size_px, uint32_t fit, float resize_multiplier = 1.0f);
  NvPlatformImage * _Nullable lookup_or_load_encoded(
      std::string_view key, NSData * _Nullable data, CGSize target_size_px, uint32_t fit, bool async_allowed,
      void (^ _Nullable on_ready)(NvPlatformImage * _Nullable image));

  void trim_memory(NvMemoryPressureLevel level) noexcept;
  void clear() noexcept;
  void drain() noexcept;
  size_t size() const noexcept;
  size_t total_bytes() const noexcept;
  size_t capacity() const noexcept;
  size_t max_bytes() const noexcept;
  uint64_t generation() const noexcept;

 private:
  NvAppleImageCacheCore * _Nullable core_ = nullptr;
};

AppleImageCache &shared_image_cache();

#if TARGET_OS_OSX
/// Complete embedded image requests inline while drawing a one-shot frame.
/// The policy is scoped to the calling thread. URL requests remain asynchronous.
class ScopedEmbeddedImageDecode final {
 public:
  ScopedEmbeddedImageDecode() noexcept;
  ~ScopedEmbeddedImageDecode();
  ScopedEmbeddedImageDecode(const ScopedEmbeddedImageDecode &) = delete;
  ScopedEmbeddedImageDecode &operator=(const ScopedEmbeddedImageDecode &) = delete;

 private:
  bool previous_;
};
#endif

struct ImageRequest {
  std::string url;
  NSData * _Nullable encoded = nil;
  std::string encoded_key;
  std::weak_ptr<AppleImageCache> encoded_cache;
  CGSize target_px = CGSizeZero;
  uint32_t fit = NV_IMAGE_FIT_COVER;
};

typedef BOOL (^ImageSink)(NvPlatformImage * _Nullable image);
NvPlatformImage * _Nullable issue_image_request(std::shared_ptr<const ImageRequest> request, ImageSink _Nonnull sink);
void trim_all_image_caches(NvMemoryPressureLevel level) noexcept;
size_t live_image_cache_count() noexcept;
bool is_tiny_encoded(NSData * _Nullable data);
std::string encoded_bytes_cache_key(std::span<const uint8_t> bytes);
NvPlatformImage * _Nullable decode_image_data(NSData * _Nullable data);
NvPlatformImage * _Nullable decode_image_data_scaled(
    NSData * _Nullable data, CGSize target_size_px, uint32_t fit,
    size_t * _Nullable out_bytes = nullptr, uint16_t * _Nullable out_bucket = nullptr, bool * _Nullable out_is_natural = nullptr);

}  // namespace nv::image::apple
