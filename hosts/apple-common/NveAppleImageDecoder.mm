#import "NveAppleImageDecoder.h"

#import <QuartzCore/QuartzCore.h>

#include <nve/host/xxh64.hpp>

#include <algorithm>
#include <array>
#include <cctype>
#include <cinttypes>
#include <cmath>
#include <cstdio>
#include <string>

namespace nve::apple {

namespace {

std::string ascii_lower(std::string_view sv) {
  std::string out;
  out.reserve(sv.size());
  for (unsigned char ch : sv) {
    out.push_back(static_cast<char>(std::tolower(ch)));
  }
  return out;
}

struct ImageProps {
  CGSize natural = CGSizeZero;
  int orientation = 1;
};

/// Oriented natural pixel size and EXIF orientation read from the header without decoding pixels.
ImageProps image_properties(CGImageSourceRef source) {
  ImageProps out{};
  if (source == nullptr) {
    return out;
  }
  CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(source, 0, nullptr);
  if (props == nullptr) {
    return out;
  }
  double w = 0.0;
  double h = 0.0;
  int orientation = 1;
  if (auto n = static_cast<CFNumberRef>(CFDictionaryGetValue(props, kCGImagePropertyPixelWidth))) {
    CFNumberGetValue(n, kCFNumberDoubleType, &w);
  }
  if (auto n = static_cast<CFNumberRef>(CFDictionaryGetValue(props, kCGImagePropertyPixelHeight))) {
    CFNumberGetValue(n, kCFNumberDoubleType, &h);
  }
  if (auto n = static_cast<CFNumberRef>(CFDictionaryGetValue(props, kCGImagePropertyOrientation))) {
    CFNumberGetValue(n, kCFNumberIntType, &orientation);
  }
  CFRelease(props);
  if (w <= 0.0 || h <= 0.0) {
    return out;
  }
  out.orientation = (orientation >= 1 && orientation <= 8) ? orientation : 1;
  out.natural = out.orientation >= 5 ? CGSizeMake(h, w) : CGSizeMake(w, h);
  return out;
}

CGImageSourceRef _Nullable create_data_source(NSData * _Nullable data) {
  if (data == nil || data.length == 0u) {
    return nullptr;
  }
  NSDictionary *src_opts = @{(__bridge NSString *)kCGImageSourceShouldCache : @NO};
  return CGImageSourceCreateWithData((__bridge CFDataRef)data, (__bridge CFDictionaryRef)src_opts);
}

NvePlatformImage * _Nullable wrap_cgimage_preserving_natural_size(CGImageRef cg, CGSize natural_size) {
  const size_t cg_w = CGImageGetWidth(cg);
  const size_t cg_h = CGImageGetHeight(cg);
  const CGFloat nat_w = natural_size.width > 0.0 ? natural_size.width : static_cast<CGFloat>(cg_w);
  const CGFloat nat_h = natural_size.height > 0.0 ? natural_size.height : static_cast<CGFloat>(cg_h);
#if TARGET_OS_OSX
  return [[NSImage alloc] initWithCGImage:cg size:NSMakeSize(nat_w, nat_h)];
#else
  // `UIImage.size` is `(CGImageGetWidth / scale, CGImageGetHeight / scale)`. Choosing
  // `scale = cg_w / nat_w` preserves exact natural point size for `Center` and `ScaleDown`.
  (void)nat_h;
  const CGFloat scale = nat_w > 0.0 ? std::max<CGFloat>(0.01, static_cast<CGFloat>(cg_w) / nat_w) : 1.0;
  return [UIImage imageWithCGImage:cg scale:scale orientation:UIImageOrientationUp];
#endif
}

CGImageRef _Nullable create_thumbnail(CGImageSourceRef source, double max_pixel_size) {
  NSDictionary *opts = @{
    (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways : @YES,
    (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform : @YES,
    (__bridge NSString *)kCGImageSourceShouldCacheImmediately : @YES,
    (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize : @(max_pixel_size),
  };
  return CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)opts);
}

DecodedAppleImage decode_cg_image_source(
    CGImageSourceRef source, CGSize target_px, ImageResizeMode mode, std::optional<uint16_t> explicit_bucket) {
  DecodedAppleImage out{};
  if (source == nullptr) {
    return out;
  }
  const ImageProps props = image_properties(source);
  const double nat_max = std::max(props.natural.width, props.natural.height);
  const bool small_icon = nat_max > 0.0 && nat_max <= static_cast<double>(kSmallIconNaturalThresholdPx);
  const uint16_t bucket = explicit_bucket ? (small_icon ? 0u : *explicit_bucket)
                                          : compute_target_bucket(props.natural, target_px, mode);
  const bool should_downscale = bucket > 0u && (nat_max <= 0.0 || static_cast<double>(bucket) < nat_max);

  CGImageRef cg = should_downscale ? create_thumbnail(source, bucket) : nullptr;
  if (cg == nullptr) {
    // `CGImageSourceCreateImageAtIndex` ignores EXIF orientation while `natural` is already
    // transposed for orientations 5–8, so oriented sources take the transform-applying thumbnail
    // path at full natural size instead.
    if (props.orientation != 1 && nat_max > 0.0) {
      cg = create_thumbnail(source, nat_max);
    } else {
      NSDictionary *opts = @{(__bridge NSString *)kCGImageSourceShouldCacheImmediately : @YES};
      cg = CGImageSourceCreateImageAtIndex(source, 0, (__bridge CFDictionaryRef)opts);
    }
  }
  if (cg == nullptr) {
    return out;
  }
  const size_t cg_w = CGImageGetWidth(cg);
  const size_t cg_h = CGImageGetHeight(cg);
  if (cg_w == 0u || cg_h == 0u) {
    CGImageRelease(cg);
    return out;
  }
  out.natural = props.natural.width > 0.0 ? props.natural : CGSizeMake(cg_w, cg_h);
  out.bytes = std::max<size_t>(1u, CGImageGetBytesPerRow(cg) * cg_h);
  out.is_natural = static_cast<CGFloat>(cg_w) >= out.natural.width && static_cast<CGFloat>(cg_h) >= out.natural.height;
  out.bucket = out.is_natural ? 0u : bucket;
  out.image = wrap_cgimage_preserving_natural_size(cg, out.natural);
  CGImageRelease(cg);
  return out;
}

/// Base64-decodes the payload of a `data:image/...;base64,...` URI (`nil` when malformed).
NSData * _Nullable decode_data_uri_payload(std::string_view src) {
  const size_t comma = src.find(',');
  if (comma == std::string_view::npos || comma + 1u >= src.size()) {
    return nil;
  }
  const std::string header = ascii_lower(src.substr(0u, comma));
  if (header.find("data:image/") != 0u || header.find(";base64") == std::string::npos) {
    return nil;
  }
  const std::string_view payload = src.substr(comma + 1u);
  NSString *b64 = [[NSString alloc] initWithBytes:payload.data() length:payload.size() encoding:NSASCIIStringEncoding];
  if (b64 == nil || b64.length == 0u) {
    return nil;
  }
  return [[NSData alloc] initWithBase64EncodedString:b64 options:NSDataBase64DecodingIgnoreUnknownCharacters];
}

NSURL * _Nullable file_url(std::string_view src) {
  NSString *urlStr = [[NSString alloc] initWithBytes:src.data() length:src.size() encoding:NSUTF8StringEncoding];
  NSURL *url = urlStr != nil ? [NSURL URLWithString:urlStr] : nil;
  if (url == nil || !url.isFileURL) {
    const std::string_view rawPath = src.substr(7u);
    NSString *pathStr = [[NSString alloc] initWithBytes:rawPath.data() length:rawPath.size() encoding:NSUTF8StringEncoding];
    url = pathStr != nil ? [NSURL fileURLWithPath:pathStr.stringByRemovingPercentEncoding ?: pathStr] : nil;
  }
  return (url != nil && url.isFileURL) ? url : nil;
}

std::string_view trim_ascii(std::string_view sv) noexcept {
  while (!sv.empty() && std::isspace(static_cast<unsigned char>(sv.front()))) sv.remove_prefix(1u);
  while (!sv.empty() && std::isspace(static_cast<unsigned char>(sv.back()))) sv.remove_suffix(1u);
  return sv;
}

}  // namespace

bool starts_with_icase(std::string_view text, std::string_view prefix) noexcept {
  if (text.size() < prefix.size()) {
    return false;
  }
  for (size_t i = 0; i < prefix.size(); ++i) {
    if (std::tolower(static_cast<unsigned char>(text[i])) != std::tolower(static_cast<unsigned char>(prefix[i]))) {
      return false;
    }
  }
  return true;
}

uint16_t compute_target_bucket(CGSize natural, CGSize target_px, ImageResizeMode mode) noexcept {
  const double nw = natural.width;
  const double nh = natural.height;
  if (nw <= 0.0 || nh <= 0.0) {
    return 0u;
  }
  const double nat_max = std::max(nw, nh);
  if (nat_max <= static_cast<double>(kSmallIconNaturalThresholdPx) || mode == ImageResizeMode::Center) {
    return 0u;
  }
  if (target_px.width <= 0.0 || target_px.height <= 0.0) {
    return 0u;
  }
  const double sx = target_px.width / nw;
  const double sy = target_px.height / nh;
  const double scale =
      (mode == ImageResizeMode::Cover || mode == ImageResizeMode::Stretch) ? std::max(sx, sy) : std::min(sx, sy);
  if (!std::isfinite(scale) || scale >= 1.0) {
    return 0u;
  }
  const uint32_t needed = static_cast<uint32_t>(std::ceil(std::max(1.0, nat_max * scale)));
  if (needed >= static_cast<uint32_t>(std::ceil(nat_max))) {
    return 0u;
  }
  return quantize_image_bucket(needed);
}

DecodedAppleImage decode_apple_data(
    NSData * _Nullable data, CGSize target_px, ImageResizeMode mode, std::optional<uint16_t> explicit_bucket) {
  @autoreleasepool {
    CGImageSourceRef source = create_data_source(data);
    if (source == nullptr) {
      return {};
    }
    DecodedAppleImage out = decode_cg_image_source(source, target_px, mode, explicit_bucket);
    CFRelease(source);
    return out;
  }
}

DecodedAppleImage decode_apple_source(
    std::string_view raw, CGSize target_px, ImageResizeMode mode, std::optional<uint16_t> explicit_bucket) {
  const std::string_view src = trim_ascii(raw);
  @autoreleasepool {
    if (starts_with_icase(src, "data:")) {
      return decode_apple_data(decode_data_uri_payload(src), target_px, mode, explicit_bucket);
    }
    if (starts_with_icase(src, "file://")) {
      NSURL *url = file_url(src);
      if (url == nil) {
        return {};
      }
      NSDictionary *src_opts = @{(__bridge NSString *)kCGImageSourceShouldCache : @NO};
      CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)url, (__bridge CFDictionaryRef)src_opts);
      if (source == nullptr) {
        return {};
      }
      DecodedAppleImage out = decode_cg_image_source(source, target_px, mode, explicit_bucket);
      CFRelease(source);
      return out;
    }
  }
  return {};
}

CGSize encoded_natural_size(NSData * _Nullable data) {
  CGImageSourceRef source = create_data_source(data);
  if (source == nullptr) {
    return CGSizeZero;
  }
  const CGSize natural = image_properties(source).natural;
  CFRelease(source);
  return natural;
}

CGFloat backing_scale(NvePlatformView *_Nullable view) {
#if TARGET_OS_OSX
  const CGFloat window = view.window != nil ? view.window.backingScaleFactor : 0.0;
  const CGFloat screen = NSScreen.mainScreen != nil ? NSScreen.mainScreen.backingScaleFactor : 0.0;
  return window > 0.0 ? window : (screen > 0.0 ? screen : 2.0);
#else
  const CGFloat scale = view != nil ? view.traitCollection.displayScale : 0.0;
  return scale > 0.0 ? scale : 2.0;
#endif
}

bool is_tiny_encoded(NSData * _Nullable data) {
  if (data == nil || data.length > kSyncInlineDecodeMaxBytes) {
    return false;
  }
  const CGSize natural = encoded_natural_size(data);  // zero (undecodable) fails fast synchronously
  return std::max(natural.width, natural.height) <= static_cast<CGFloat>(kSmallIconNaturalThresholdPx);
}

bool is_tiny_inline_source(std::string_view raw) {
  const std::string_view src = trim_ascii(raw);
  if (!starts_with_icase(src, "data:") || src.size() > kSyncInlineDecodeMaxBytes * 4u / 3u + 64u) {
    return false;
  }
  @autoreleasepool {
    NSData *payload = decode_data_uri_payload(src);
    return payload == nil || is_tiny_encoded(payload);
  }
}

std::string encoded_bytes_cache_key(std::span<const uint8_t> bytes) {
  char key[48];
  std::snprintf(key, sizeof key, "nve-res://enc/%016" PRIx64 "-%zu", nve::host::xxh64(bytes), bytes.size());
  return key;
}

uint16_t quantize_image_bucket(uint32_t px) noexcept {
  if (px == 0u) {
    return 0u;
  }
  for (uint16_t b : NVE_IMAGE_DECODE_BUCKETS) {
    if (px <= static_cast<uint32_t>(b)) {
      return b;
    }
  }
  return 0u;
}

NvePlatformImage * _Nullable decode_image_data(NSData * _Nullable data) {
  return decode_image_data_scaled(data, CGSizeZero, ImageResizeMode::Center, nullptr, nullptr, nullptr);
}

NvePlatformImage * _Nullable decode_image_data_scaled(
    NSData * _Nullable data,
    CGSize target_size_px,
    ImageResizeMode mode,
    size_t * _Nullable out_bytes,
    uint16_t * _Nullable out_bucket,
    bool * _Nullable out_is_natural) {
  DecodedAppleImage res = decode_apple_data(data, target_size_px, mode, std::nullopt);
  if (out_bytes != nullptr) *out_bytes = res.bytes;
  if (out_bucket != nullptr) *out_bucket = res.bucket;
  if (out_is_natural != nullptr) *out_is_natural = res.is_natural;
  return res.image;
}

ImageResizeMode parse_image_resize_mode(std::string_view raw) noexcept {
  if (raw.empty()) {
    return ImageResizeMode::Cover;
  }
  const std::string lower = ascii_lower(raw);
  if (lower == "contain") {
    return ImageResizeMode::Contain;
  }
  if (lower == "stretch") {
    return ImageResizeMode::Stretch;
  }
  if (lower == "center") {
    return ImageResizeMode::Center;
  }
  if (lower == "scale-down" || lower == "scaledown") {
    return ImageResizeMode::ScaleDown;
  }
  return ImageResizeMode::Cover;
}

void apply_image_resize_mode(
    NvePlatformImageView * _Nullable image_view,
    ImageResizeMode mode,
    float border_radius) {
  if (image_view == nil) {
    return;
  }
  const BOOL hasRadius = border_radius > 0.0f;
#if TARGET_OS_OSX
  image_view.wantsLayer = YES;
  image_view.imageAlignment = NSImageAlignCenter;
  switch (mode) {
    case ImageResizeMode::Cover:
      image_view.imageScaling = NSImageScaleProportionallyUpOrDown;
      image_view.layer.contentsGravity = kCAGravityResizeAspectFill;
      image_view.layer.masksToBounds = YES;
      break;
    case ImageResizeMode::Contain:
      image_view.imageScaling = NSImageScaleProportionallyUpOrDown;
      image_view.layer.contentsGravity = kCAGravityResizeAspect;
      image_view.layer.masksToBounds = hasRadius;
      break;
    case ImageResizeMode::Stretch:
      image_view.imageScaling = NSImageScaleAxesIndependently;
      image_view.layer.contentsGravity = kCAGravityResize;
      image_view.layer.masksToBounds = hasRadius;
      break;
    case ImageResizeMode::ScaleDown:
      image_view.imageScaling = NSImageScaleProportionallyDown;
      image_view.layer.contentsGravity = kCAGravityCenter;
      image_view.layer.masksToBounds = YES;
      break;
    case ImageResizeMode::Center:
      image_view.imageScaling = NSImageScaleNone;
      image_view.layer.contentsGravity = kCAGravityCenter;
      image_view.layer.masksToBounds = YES;
      break;
  }
#else
  switch (mode) {
    case ImageResizeMode::Cover:
      image_view.contentMode = UIViewContentModeScaleAspectFill;
      image_view.clipsToBounds = YES;
      break;
    case ImageResizeMode::Contain:
      image_view.contentMode = UIViewContentModeScaleAspectFit;
      image_view.clipsToBounds = hasRadius;
      break;
    case ImageResizeMode::Stretch:
      image_view.contentMode = UIViewContentModeScaleToFill;
      image_view.clipsToBounds = hasRadius;
      break;
    case ImageResizeMode::Center:
      image_view.contentMode = UIViewContentModeCenter;
      image_view.clipsToBounds = YES;
      break;
    case ImageResizeMode::ScaleDown: {
      const CGSize img = image_view.image.size;
      const CGSize box = image_view.bounds.size;
      image_view.contentMode = (img.width > box.width || img.height > box.height) ? UIViewContentModeScaleAspectFit
                                                                                 : UIViewContentModeCenter;
      image_view.clipsToBounds = YES;
      break;
    }
  }
#endif
}

} // namespace nve::apple
