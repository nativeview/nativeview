#pragma once

// Internal ImageIO decode helpers shared by `AppleImageCache` (not part of the public host API).

#import "NveAppleImageCache.h"
#import "NveAppleSupport.h"

#import <ImageIO/ImageIO.h>

#include <nve/generated/nve_image_cache_policy.generated.h>

#include <optional>
#include <span>
#include <string>
#include <string_view>

namespace nve::apple {

inline constexpr uint32_t kSmallIconNaturalThresholdPx = NVE_SMALL_ICON_NATURAL_THRESHOLD_PX;
inline constexpr size_t kSyncInlineDecodeMaxBytes = NVE_SYNC_INLINE_DECODE_MAX_BYTES;

struct DecodedAppleImage {
  NvePlatformImage * _Nullable image = nil;
  size_t bytes = 0u;
  uint16_t bucket = 0u;
  bool is_natural = true;
  /// Oriented natural pixel size (EXIF 5–8 transposed); zero when the header is unreadable.
  CGSize natural = CGSizeZero;
};

bool starts_with_icase(std::string_view text, std::string_view prefix) noexcept;

/// Aspect-aware quantized bucket for `natural` drawn into `target_px` (`0` = natural size).
uint16_t compute_target_bucket(CGSize natural, CGSize target_px, ImageResizeMode mode) noexcept;

/// Decodes `data` (or a `data:` / `file://` URI) at `explicit_bucket` when natural dimensions are
/// already known (`0` = natural size), else at the bucket derived from `target_px` / `mode`.
DecodedAppleImage decode_apple_data(
    NSData * _Nullable data, CGSize target_px, ImageResizeMode mode, std::optional<uint16_t> explicit_bucket);
DecodedAppleImage decode_apple_source(
    std::string_view src, CGSize target_px, ImageResizeMode mode, std::optional<uint16_t> explicit_bucket);

/// `<= 4 KiB` encoded AND header max edge `<= 256 px`: safe to decode synchronously on first hit.
bool is_tiny_encoded(NSData * _Nullable data);

/// Physical pixels per point of `view` (its window / screen, else the main screen, else 2).
CGFloat backing_scale(NvePlatformView *_Nullable view);

/// Oriented natural pixel size read from the encoded header (no pixel decode); zero if unreadable.
CGSize encoded_natural_size(NSData * _Nullable data);
/// Tiny inline `data:` URI by the same rule; `file://` and other sources are never tiny.
bool is_tiny_inline_source(std::string_view src);

/// Content-addressed cache key for inline `ImageSrc::EncodedBytes` (`nve-res://enc/<xxh64>-<len>`),
/// identical to the Rust backend's `format_encoded_bytes_key`.
std::string encoded_bytes_cache_key(std::span<const uint8_t> bytes);

} // namespace nve::apple
