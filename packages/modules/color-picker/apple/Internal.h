#pragma once

#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#else
#import <UIKit/UIKit.h>
#endif

#include <cmath>
#include <cstdint>

namespace nv::color_picker::apple {

inline CGColorSpaceRef _Nullable srgb_color_space() noexcept {
  static CGColorSpaceRef cs = nullptr;
  static dispatch_once_t onceToken;
  dispatch_once(&onceToken, ^{
    cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  });
  return cs;
}

inline uint32_t normalize_rgba_alpha(uint32_t packed, bool supports_alpha) noexcept {
  return supports_alpha ? packed : (packed | 0xFF000000u);
}

inline uint8_t clamp_channel_u8(CGFloat c) noexcept {
  if (!std::isfinite(c) || c <= 0.0) return 0u;
  if (c >= 1.0) return 255u;
  return static_cast<uint8_t>(std::lround(c * 255.0));
}

/// Converts any `CGColorRef` (including Display-P3, Extended sRGB, and Grayscale) into a packed
/// engine sRGB RGBA8888 word (`r | g<<8 | b<<16 | a<<24`), clamping alpha to `0xFF` when
/// `!supports_alpha`.
inline uint32_t rgba_from_cgcolor(CGColorRef _Nullable cg, bool supports_alpha, uint32_t fallback) noexcept {
  if (cg == nullptr) return normalize_rgba_alpha(fallback, supports_alpha);
  CGColorSpaceRef srgb = srgb_color_space();
  CGColorRef converted = srgb != nullptr
      ? CGColorCreateCopyByMatchingToColorSpace(srgb, kCGRenderingIntentDefault, cg, nullptr)
      : nullptr;
  CGColorRef src = converted != nullptr ? converted : cg;
  const size_t n = CGColorGetNumberOfComponents(src);
  const CGFloat *comps = CGColorGetComponents(src);
  uint32_t out = fallback;
  if (comps != nullptr && n >= 4u) {
    const uint8_t r = clamp_channel_u8(comps[0]);
    const uint8_t g = clamp_channel_u8(comps[1]);
    const uint8_t b = clamp_channel_u8(comps[2]);
    const uint8_t a = supports_alpha ? clamp_channel_u8(comps[3]) : 0xFFu;
    out = static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
          (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u);
  } else if (comps != nullptr && n == 2u) {
    const uint8_t v = clamp_channel_u8(comps[0]);
    const uint8_t a = supports_alpha ? clamp_channel_u8(comps[1]) : 0xFFu;
    out = static_cast<uint32_t>(v) | (static_cast<uint32_t>(v) << 8u) |
          (static_cast<uint32_t>(v) << 16u) | (static_cast<uint32_t>(a) << 24u);
  }
  if (converted != nullptr) CGColorRelease(converted);
  return normalize_rgba_alpha(out, supports_alpha);
}

#if TARGET_OS_OSX
inline NSColor *_Nonnull nscolor_from_rgba(uint32_t packed) {
  const CGFloat r = static_cast<CGFloat>(packed & 0xFFu) / 255.0;
  const CGFloat g = static_cast<CGFloat>((packed >> 8u) & 0xFFu) / 255.0;
  const CGFloat b = static_cast<CGFloat>((packed >> 16u) & 0xFFu) / 255.0;
  const CGFloat a = static_cast<CGFloat>((packed >> 24u) & 0xFFu) / 255.0;
  return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
}

inline uint32_t rgba_from_nscolor(NSColor *_Nullable color, bool supports_alpha, uint32_t fallback) {
  if (color == nil) return normalize_rgba_alpha(fallback, supports_alpha);
  NSColor *srgb = [color colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  if (srgb != nil) {
    CGFloat r = 0.0, g = 0.0, b = 0.0, a = 1.0;
    [srgb getRed:&r green:&g blue:&b alpha:&a];
    const uint8_t ru = clamp_channel_u8(r);
    const uint8_t gu = clamp_channel_u8(g);
    const uint8_t bu = clamp_channel_u8(b);
    const uint8_t au = supports_alpha ? clamp_channel_u8(a) : 0xFFu;
    return static_cast<uint32_t>(ru) | (static_cast<uint32_t>(gu) << 8u) |
           (static_cast<uint32_t>(bu) << 16u) | (static_cast<uint32_t>(au) << 24u);
  }
  return rgba_from_cgcolor(color.CGColor, supports_alpha, fallback);
}
#else
inline UIColor *_Nonnull uicolor_from_rgba(uint32_t packed) {
  const CGFloat comps[4] = {
      static_cast<CGFloat>(packed & 0xFFu) / 255.0,
      static_cast<CGFloat>((packed >> 8u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((packed >> 16u) & 0xFFu) / 255.0,
      static_cast<CGFloat>((packed >> 24u) & 0xFFu) / 255.0,
  };
  CGColorSpaceRef srgb = srgb_color_space();
  if (srgb != nullptr) {
    CGColorRef cg = CGColorCreate(srgb, comps);
    if (cg != nullptr) {
      UIColor *out = [UIColor colorWithCGColor:cg];
      CGColorRelease(cg);
      return out;
    }
  }
  return [UIColor colorWithRed:comps[0] green:comps[1] blue:comps[2] alpha:comps[3]];
}
#endif

inline NSString *_Nonnull format_hex_nsstring(uint32_t packed, bool supports_alpha) {
  static constexpr char kHex[] = "0123456789abcdef";
  const uint8_t r = static_cast<uint8_t>(packed & 0xFFu);
  const uint8_t g = static_cast<uint8_t>((packed >> 8u) & 0xFFu);
  const uint8_t b = static_cast<uint8_t>((packed >> 16u) & 0xFFu);
  const uint8_t a = supports_alpha ? static_cast<uint8_t>((packed >> 24u) & 0xFFu) : 0xFFu;
  char buf[9];
  buf[0] = '#';
  buf[1] = kHex[r >> 4u];
  buf[2] = kHex[r & 0x0Fu];
  buf[3] = kHex[g >> 4u];
  buf[4] = kHex[g & 0x0Fu];
  buf[5] = kHex[b >> 4u];
  buf[6] = kHex[b & 0x0Fu];
  buf[7] = kHex[a >> 4u];
  buf[8] = kHex[a & 0x0Fu];
  return [[NSString alloc] initWithBytes:buf
                                  length:(supports_alpha ? 9u : 7u)
                                encoding:NSUTF8StringEncoding];
}

}  // namespace nv::color_picker::apple
