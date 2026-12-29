// Shared CoreText single-line typographic cache for Apple custom-painted leaves (`date-text`, `gauge`).
#pragma once

#ifdef __OBJC__

#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>
#import <Foundation/Foundation.h>
#include <nv/host/platform/apple_cg.h>

#include <cmath>
#include <cstdint>
#include <string>
#include <string_view>
#include <utility>

namespace nv::apple_util {

/// Cached `CTLineRef` keyed by `(text, font_size, font_weight, italic, color_rgba)`.
struct CachedCoreTextLine {
  std::string text;
  CGFloat font_size = 0.0;
  uint16_t font_weight = 400u;
  bool italic = false;
  uint32_t color_rgba = 0u;
  CTLineRef line = nullptr;
  CGFloat width = 0.0;
  CGFloat ascent = 0.0;
  CGFloat descent = 0.0;

  CachedCoreTextLine() = default;
  ~CachedCoreTextLine() { reset(); }
  CachedCoreTextLine(const CachedCoreTextLine &) = delete;
  CachedCoreTextLine &operator=(const CachedCoreTextLine &) = delete;

  CachedCoreTextLine(CachedCoreTextLine &&o) noexcept
      : text(std::move(o.text)),
        font_size(o.font_size),
        font_weight(o.font_weight),
        italic(o.italic),
        color_rgba(o.color_rgba),
        line(o.line),
        width(o.width),
        ascent(o.ascent),
        descent(o.descent) {
    o.line = nullptr;
  }

  CachedCoreTextLine &operator=(CachedCoreTextLine &&o) noexcept {
    if (this != &o) {
      reset();
      text = std::move(o.text);
      font_size = o.font_size;
      font_weight = o.font_weight;
      italic = o.italic;
      color_rgba = o.color_rgba;
      line = o.line;
      width = o.width;
      ascent = o.ascent;
      descent = o.descent;
      o.line = nullptr;
    }
    return *this;
  }

  void reset() noexcept {
    if (line != nullptr) {
      CFRelease(line);
      line = nullptr;
    }
    text.clear();
    font_size = 0.0;
    font_weight = 400u;
    italic = false;
    color_rgba = 0u;
    width = ascent = descent = 0.0;
  }

  /// Ensures `line` matches `(sv, fs, weight, it, rgba)`, invoking `create_font()` only on miss.
  template <class CreateFontFn>
  bool ensure(std::string_view sv, CGFloat fs, uint16_t weight, bool it, uint32_t rgba,
              CreateFontFn &&create_font) noexcept {
    if (sv.empty()) {
      reset();
      return false;
    }
    const CGFloat safe_fs = (std::isfinite(fs) && fs > 0.0) ? fs : static_cast<CGFloat>(14.0);
    if (line != nullptr && font_size == safe_fs && font_weight == weight && italic == it &&
        color_rgba == rgba && text == sv) {
      return true;
    }
    reset();
    CFStringRef str = CFStringCreateWithBytes(
        kCFAllocatorDefault, reinterpret_cast<const UInt8 *>(sv.data()),
        static_cast<CFIndex>(sv.size()), kCFStringEncodingUTF8, false);
    if (str == nullptr) return false;
    CTFontRef font = create_font();
    CGColorSpaceRef cs = nv_cg_srgb_space();
    const CGFloat comps[4] = {
        static_cast<CGFloat>(rgba & 0xFFu) / 255.0,
        static_cast<CGFloat>((rgba >> 8u) & 0xFFu) / 255.0,
        static_cast<CGFloat>((rgba >> 16u) & 0xFFu) / 255.0,
        static_cast<CGFloat>((rgba >> 24u) & 0xFFu) / 255.0,
    };
    CGColorRef color = cs != nullptr ? CGColorCreate(cs, comps) : nullptr;
    CFDictionaryRef attrs = nullptr;
    if (font != nullptr && color != nullptr) {
      const void *keys[2] = {kCTFontAttributeName, kCTForegroundColorAttributeName};
      const void *vals[2] = {font, color};
      attrs = CFDictionaryCreate(
          kCFAllocatorDefault, keys, vals, 2, &kCFTypeDictionaryKeyCallBacks,
          &kCFTypeDictionaryValueCallBacks);
    }
    CFAttributedStringRef attr_str =
        attrs != nullptr ? CFAttributedStringCreate(kCFAllocatorDefault, str, attrs) : nullptr;
    CTLineRef created = attr_str != nullptr ? CTLineCreateWithAttributedString(attr_str) : nullptr;
    if (attr_str != nullptr) CFRelease(attr_str);
    if (attrs != nullptr) CFRelease(attrs);
    if (color != nullptr) CGColorRelease(color);
    if (font != nullptr) CFRelease(font);
    CFRelease(str);
    if (created == nullptr) return false;
    CGFloat leading = 0.0;
    width = static_cast<CGFloat>(CTLineGetTypographicBounds(created, &ascent, &descent, &leading));
    line = created;
    try {
      text.assign(sv);
    } catch (...) {
      reset();
      return false;
    }
    font_size = safe_fs;
    font_weight = weight;
    italic = it;
    color_rgba = rgba;
    return true;
  }
};

}  // namespace nv::apple_util

#endif  // __OBJC__
