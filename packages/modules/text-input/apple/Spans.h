#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/text_input/spans.hpp>

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

namespace nv::text_input::apple {

struct AppleSpansCacheKey {
  bool initialized = false;
  bool has_spans = false;
  uint64_t spans_hash = 0u;
  std::string text;
  uint32_t base_rgba = 0u;
  float font_size = 0.0f;
  uint16_t font_weight = 400u;
  bool italic = false;
  std::string font_family;

  void invalidate() noexcept { initialized = false; }

  friend bool operator==(const AppleSpansCacheKey &, const AppleSpansCacheKey &) = default;
};

/// Clamps UTF-8 byte offsets `[start_byte, end_byte)` to UTF-8 scalar boundaries inside `utf8`
/// (matching Rust `clamp_span_to_text`) and converts the clamped slice to a UTF-16 `NSRange`.
NSRange clamp_utf8_span_to_nsrange(std::string_view utf8, uint32_t start_byte, uint32_t end_byte) noexcept;

/// Decodes `nv.res.text_input_spans` from `resources` (returning `std::nullopt` if absent,
/// empty, malformed, or `secure` is true).
std::optional<nv::text_input::DecodedTextInputSpans> decode_apple_spans_resource(
    NvAppleResourceProvider _Nullable resources, uint32_t spans_res, bool secure);

/// Applies (or clears) styled attributed-string spans onto an AppKit `NSTextField` (or its active
/// field editor) or UIKit `UITextField` / `UITextView`, strictly preserving caret/selection and
/// skipping mutations while IME composition (`hasMarkedText` / `markedTextRange`) is active.
void apply_text_input_spans(NvPlatformView *_Nullable view, const nv::apple::NodeStyle &style,
                            const nv::text_input::DecodedTextInputSpans *_Nullable spans, bool secure,
                            AppleSpansCacheKey &cache_key);

}  // namespace nv::text_input::apple
