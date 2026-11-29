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

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <string>
#include <string_view>

namespace nve::apple {

/// OS memory-pressure severity matching `nve_backend_skia::gpu::MemoryPressureLevel`.
enum class MemoryPressureLevel : uint8_t {
  Moderate = 1,
  Background = 2,
  Critical = 3,
};

/// Cross-platform image scaling mode matching React Native `Image.resizeMode`.
enum class ImageResizeMode : uint8_t {
  Cover = 0,
  Contain = 1,
  Stretch = 2,
  Center = 3,
  /// CSS `scale-down`: `Center` when the image fits, else `Contain`.
  ScaleDown = 4,
};

/// Parse `resizeMode` / `resize_mode` raw prop string (case-insensitive, defaults to `Cover`).
ImageResizeMode parse_image_resize_mode(std::string_view raw) noexcept;

/// Apply `ImageResizeMode` and clipping (`clipsToBounds` / `masksToBounds`) to an `NSImageView`
/// (macOS) or `UIImageView` (iOS).
void apply_image_resize_mode(
    NvePlatformImageView * _Nullable image_view,
    ImageResizeMode mode,
    float border_radius);

/// Quantize a physical pixel max-edge up to the nearest half-octave bucket (`0` = natural size).
uint16_t quantize_image_bucket(uint32_t px) noexcept;

/// Default byte budget for `AppleImageCache` (`128 MiB` macOS / `48 MiB` iOS).
#if TARGET_OS_OSX
inline constexpr size_t kDefaultAppleImageCacheBytes = 128u * 1024u * 1024u;
#else
inline constexpr size_t kDefaultAppleImageCacheBytes = 48u * 1024u * 1024u;
#endif

/// Thread-safe byte-bounded quantized-LRU decoded image cache supporting `data:image/...;base64,...`,
/// `file://...`, and inline encoded bytes with off-main `ImageIO` thumbnail decoding and
/// generation-fenced OS memory-pressure trimming.
class AppleImageCache {
 public:
  /// `decode_gate`, when set, runs on the decode thread before every decode (tests block it so a
  /// purge or a full queue deterministically lands while decodes are in flight).
  explicit AppleImageCache(
      size_t max_entries = 128u,
      size_t max_bytes = kDefaultAppleImageCacheBytes,
      std::function<void()> decode_gate = {});
  ~AppleImageCache();

  AppleImageCache(const AppleImageCache &) = delete;
  AppleImageCache &operator=(const AppleImageCache &) = delete;

  /// Synchronously decode or return cached full-resolution `NSImage` / `UIImage` for `src`.
  NvePlatformImage * _Nullable image_for_source(std::string_view src);

  /// Target-size-aware quantized lookup or off-main thumbnail decode for URI `src`.
  /// Returns an immediate cached image (or placeholder) if resident. Built for retained-mode hosts
  /// that only re-request on change, so every async request is answered on the main queue:
  /// `on_ready(image)` with a current-generation decode (even when too large to cache), or
  /// `on_ready(nil)` meaning "request again" (fenced by a `Critical` purge, or deferred by a full
  /// queue). A decode that fails answers nothing: a broken image stays empty instead of looping.
  NvePlatformImage * _Nullable lookup_or_load_source(
      std::string_view src,
      CGSize target_size_px,
      ImageResizeMode mode,
      bool async_allowed,
      void (^ _Nullable on_ready)(NvePlatformImage * _Nullable image));

  /// Target-size-aware quantized lookup or off-main thumbnail decode for inline encoded bytes.
  NvePlatformImage * _Nullable lookup_or_load_encoded(
      std::string_view key,
      NSData * _Nullable data,
      CGSize target_size_px,
      ImageResizeMode mode,
      bool async_allowed,
      void (^ _Nullable on_ready)(NvePlatformImage * _Nullable image));

  /// Trim resident bitmaps under OS memory pressure (`Moderate` -> 50%, `Background` -> 25% macOS /
  /// 0% iOS, `Critical` -> 100% purge + generation bump cancelling stale in-flight decodes).
  void trim_memory(MemoryPressureLevel level) noexcept;

  /// Clear all cached images and bump decode generation.
  void clear() noexcept;

  /// Block until all currently queued/active background decodes finish (deterministic test hook).
  void drain() noexcept;

  /// Number of entries currently cached.
  size_t size() const noexcept;

  /// Total decoded bitmap bytes currently retained in the LRU.
  size_t total_bytes() const noexcept;

  /// Maximum entry capacity.
  size_t capacity() const noexcept;

  /// Maximum byte budget.
  size_t max_bytes() const noexcept;

  /// Current decode generation (incremented on `clear` and `Critical` trim).
  uint64_t generation() const noexcept;

  /// Opaque state (also tracked by the live-cache registry behind `trim_all_image_caches`).
  struct Impl;

 private:
  /// Shared with in-flight decode pumps so destruction never blocks on (or races) a running decode.
  std::shared_ptr<Impl> impl_;
};

/// Shared process-wide bounded-LRU image cache used by Apple host views.
AppleImageCache &shared_image_cache();

/// One retained-mode image request: a URL (through `shared_image_cache()`) or inline encoded bytes
/// (through `encoded_cache`, owned by the requesting reconciler), at physical `target_px`.
struct ImageRequest {
  std::string url;
  NSData * _Nullable encoded = nil;
  std::string encoded_key;
  /// Weak so a request outliving its reconciler re-issues nothing instead of touching a dead cache.
  std::weak_ptr<AppleImageCache> encoded_cache;
  CGSize target_px = CGSizeZero;
  ImageResizeMode fit = ImageResizeMode::Cover;
};

/// Receives a delivered image (and applies it if the request is still current) or `nil` (only asks);
/// returns whether the request is still wanted.
typedef BOOL (^ImageSink)(NvePlatformImage * _Nullable image);

/// Issues `request`, transparently re-issuing it on every "request again" answer while
/// `sink(nil)` says it is still wanted, so retained views never stay blank after a `Critical`
/// purge or a full queue. Returns the immediate image (hit / placeholder / tiny decode) or `nil`.
NvePlatformImage * _Nullable issue_image_request(std::shared_ptr<const ImageRequest> request, ImageSink _Nonnull sink);

/// Trims every live `AppleImageCache` (the shared one and every per-reconciler encoded-image
/// cache). OS memory-pressure handlers call this instead of trimming one cache.
void trim_all_image_caches(MemoryPressureLevel level) noexcept;

/// Number of live `AppleImageCache` instances (diagnostics / tests).
size_t live_image_cache_count() noexcept;

/// Decodes encoded image bytes at full natural resolution; `nil` for empty, undecodable, or 0x0 images.
NvePlatformImage * _Nullable decode_image_data(NSData * _Nullable data);

/// Decodes encoded image bytes downscaled via `CGImageSourceCreateThumbnailAtIndex` to fit
/// `target_size_px` / `mode` while preserving natural point dimensions (`NSImage.size` / `UIImage.scale`).
NvePlatformImage * _Nullable decode_image_data_scaled(
    NSData * _Nullable data,
    CGSize target_size_px,
    ImageResizeMode mode,
    size_t * _Nullable out_bytes = nullptr,
    uint16_t * _Nullable out_bucket = nullptr,
    bool * _Nullable out_is_natural = nullptr);

} // namespace nve::apple
