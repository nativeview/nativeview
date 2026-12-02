#pragma once

#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSImage NvePlatformImage;
typedef NSImageView NvePlatformImageView;
#else
#import <UIKit/UIKit.h>
typedef UIImage NvePlatformImage;
typedef UIImageView NvePlatformImageView;
#endif

struct NveAppleImageCacheCore;

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <span>
#include <string>
#include <string_view>

namespace nve::apple {

enum class MemoryPressureLevel : uint8_t { Moderate = 1, Background = 2, Critical = 3 };
enum class ImageResizeMode : uint8_t { Cover = 0, Contain = 1, Stretch = 2, Center = 3, ScaleDown = 4 };

ImageResizeMode parse_image_resize_mode(std::string_view raw) noexcept;
void apply_image_resize_mode(NvePlatformImageView * _Nullable image_view, ImageResizeMode mode, float border_radius);
uint16_t quantize_image_bucket(uint32_t px) noexcept;

#if TARGET_OS_OSX
inline constexpr size_t kDefaultAppleImageCacheBytes = 128u * 1024u * 1024u;
#else
inline constexpr size_t kDefaultAppleImageCacheBytes = 48u * 1024u * 1024u;
#endif

/// Thin C++/ObjC++ wrapper over the shared ARC Objective-C `NveAppleImageCacheCore`.
class AppleImageCache {
 public:
  explicit AppleImageCache(size_t max_entries = 128u, size_t max_bytes = kDefaultAppleImageCacheBytes, std::function<void()> decode_gate = {});
  ~AppleImageCache();
  AppleImageCache(const AppleImageCache &) = delete;
  AppleImageCache &operator=(const AppleImageCache &) = delete;

  NvePlatformImage * _Nullable image_for_source(std::string_view src);
  NvePlatformImage * _Nullable lookup_or_load_source(
      std::string_view src, CGSize target_size_px, ImageResizeMode mode, bool async_allowed,
      void (^ _Nullable on_ready)(NvePlatformImage * _Nullable image));
  NvePlatformImage * _Nullable lookup_or_load_encoded(
      std::string_view key, NSData * _Nullable data, CGSize target_size_px, ImageResizeMode mode, bool async_allowed,
      void (^ _Nullable on_ready)(NvePlatformImage * _Nullable image));

  void trim_memory(MemoryPressureLevel level) noexcept;
  void clear() noexcept;
  void drain() noexcept;
  size_t size() const noexcept;
  size_t total_bytes() const noexcept;
  size_t capacity() const noexcept;
  size_t max_bytes() const noexcept;
  uint64_t generation() const noexcept;

 private:
  NveAppleImageCacheCore * _Nullable core_ = nullptr;
};

AppleImageCache &shared_image_cache();

struct ImageRequest {
  std::string url;
  NSData * _Nullable encoded = nil;
  std::string encoded_key;
  std::weak_ptr<AppleImageCache> encoded_cache;
  CGSize target_px = CGSizeZero;
  ImageResizeMode fit = ImageResizeMode::Cover;
};

typedef BOOL (^ImageSink)(NvePlatformImage * _Nullable image);
NvePlatformImage * _Nullable issue_image_request(std::shared_ptr<const ImageRequest> request, ImageSink _Nonnull sink);
void trim_all_image_caches(MemoryPressureLevel level) noexcept;
size_t live_image_cache_count() noexcept;
bool is_tiny_encoded(NSData * _Nullable data);
std::string encoded_bytes_cache_key(std::span<const uint8_t> bytes);
NvePlatformImage * _Nullable decode_image_data(NSData * _Nullable data);
NvePlatformImage * _Nullable decode_image_data_scaled(
    NSData * _Nullable data, CGSize target_size_px, ImageResizeMode mode,
    size_t * _Nullable out_bytes = nullptr, uint16_t * _Nullable out_bucket = nullptr, bool * _Nullable out_is_natural = nullptr);

}  // namespace nve::apple
