// Zero-copy validator and decoder for `nv.res.mask_image` (`Visual::mask_image`),
// `MaskMode` (`Alpha | Luminance`), and `BlendMode` (`0..=16`) shared across every C++ host
// (Apple, GTK, Qt, Windows). Zero heap allocations; all URI/stop slices borrow the scene slab.
#pragma once

#include <bit>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <string_view>

#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "api.h"
#include "xxh64.hpp"

namespace nv::host {

inline constexpr Key64 kMaskImageKind = Key64(NV_TABLE_VISUAL_MASK_IMAGE_RESOURCE_KIND);

/// Returns `true` when `raw` is a valid `BlendMode` discriminant (`0..=16`).
[[nodiscard]] constexpr bool is_valid_blend_mode(uint32_t raw) noexcept {
  return raw <= NV_OVERRIDE_MIX_BLEND_MODE_MAX;
}

/// One validated `(offset, rgba)` stop inside a [`MaskImageView`].
struct MaskImageStop {
  float offset = 0.0f;
  uint32_t rgba = 0u;
  bool operator==(const MaskImageStop&) const noexcept = default;
};

/// Zero-copy borrowed view over a validated `nv.res.mask_image` payload.
struct MaskImageView {
  uint8_t tag = 0u;   // `NV_MASK_IMAGE_TAG_{LINEAR,RADIAL,CONIC,IMAGE}`
  uint8_t mode = 0u;  // `NV_MASK_MODE_{ALPHA,LUMINANCE}`
  float angle_deg = 180.0f;
  float cx = 0.5f;
  float cy = 0.5f;
  float rx = 1.0f;
  float ry = 1.0f;
  float start_angle_rad = 0.0f;
  uint32_t stop_count = 0u;
  const uint8_t* stops_bytes = nullptr;
  std::string_view uri{};

  [[nodiscard]] bool is_luminance() const noexcept { return mode == NV_MASK_MODE_LUMINANCE; }

  /// Returns validated stop `i` (`0 <= i < stop_count`) directly from the scene slab.
  [[nodiscard]] MaskImageStop stop(uint32_t i) const noexcept {
    if (stops_bytes == nullptr || i >= stop_count) return MaskImageStop{};
    const size_t off = static_cast<size_t>(i) * 8u;
    return MaskImageStop{
        std::bit_cast<float>(nv_load_u32_le(stops_bytes + off)),
        nv_load_u32_le(stops_bytes + off + 4u),
    };
  }
};

namespace detail {

[[nodiscard]] inline bool is_valid_utf8_bytes(std::span<const uint8_t> b) noexcept {
  size_t i = 0u;
  const size_t n = b.size();
  while (i < n) {
    const uint8_t c0 = b[i];
    if (c0 < 0x80u) {
      i += 1u;
    } else if (c0 >= 0xC2u && c0 <= 0xDFu) {
      if (i + 1u >= n || (b[i + 1u] & 0xC0u) != 0x80u) return false;
      i += 2u;
    } else if (c0 >= 0xE0u && c0 <= 0xEFu) {
      if (i + 2u >= n) return false;
      const uint8_t c1 = b[i + 1u], c2 = b[i + 2u];
      if ((c1 & 0xC0u) != 0x80u || (c2 & 0xC0u) != 0x80u) return false;
      if (c0 == 0xE0u && c1 < 0xA0u) return false;  // overlong
      if (c0 == 0xEDu && c1 >= 0xA0u) return false; // UTF-16 surrogate
      i += 3u;
    } else if (c0 >= 0xF0u && c0 <= 0xF4u) {
      if (i + 3u >= n) return false;
      const uint8_t c1 = b[i + 1u], c2 = b[i + 2u], c3 = b[i + 3u];
      if ((c1 & 0xC0u) != 0x80u || (c2 & 0xC0u) != 0x80u || (c3 & 0xC0u) != 0x80u) return false;
      if (c0 == 0xF0u && c1 < 0x90u) return false;  // overlong
      if (c0 == 0xF4u && c1 > 0x8Fu) return false;  // > U+10FFFF
      i += 4u;
    } else {
      return false;
    }
  }
  return true;
}

[[nodiscard]] inline bool starts_with_ascii_ci(std::string_view s, std::string_view prefix) noexcept {
  if (s.size() < prefix.size()) return false;
  for (size_t i = 0u; i < prefix.size(); ++i) {
    char a = s[i];
    if (a >= 'A' && a <= 'Z') a = static_cast<char>(a + ('a' - 'A'));
    if (a != prefix[i]) return false;
  }
  return true;
}

[[nodiscard]] inline bool starts_with_utf8_bom_or_ws(std::span<const uint8_t> b) noexcept {
  if (b.size() >= 3u && b[0] == 0xEFu && b[1] == 0xBBu && b[2] == 0xBFu) return true;
  if (b.size() >= 2u && b[0] == 0xC2u && (b[1] == 0x85u || b[1] == 0xA0u)) return true;
  if (b.size() >= 3u && b[0] == 0xE1u && b[1] == 0x9Au && b[2] == 0x80u) return true;
  if (b.size() >= 3u && b[0] == 0xE2u && b[1] == 0x80u &&
      ((b[2] >= 0x80u && b[2] <= 0x8Au) || b[2] == 0xA8u || b[2] == 0xA9u || b[2] == 0xAFu)) {
    return true;
  }
  if (b.size() >= 3u && b[0] == 0xE2u && b[1] == 0x81u && b[2] == 0x9Fu) return true;
  if (b.size() >= 3u && b[0] == 0xE3u && b[1] == 0x80u && b[2] == 0x80u) return true;
  return false;
}

[[nodiscard]] inline bool is_valid_mask_uri(std::span<const uint8_t> raw) noexcept {
  if (raw.empty() || raw.size() > NV_MASK_IMAGE_MAX_URI_BYTES) return false;
  if (!is_valid_utf8_bytes(raw)) return false;
  if (raw.size() >= 3u && raw[0] == 0xEFu && raw[1] == 0xBBu && raw[2] == 0xBFu) return false;
  for (size_t i = 0u; i < raw.size(); ++i) {
    const uint8_t ch = raw[i];
    if (ch < 0x20u || ch == 0x7Fu || ch == ')' || ch == '"' || ch == '\'' || ch == '\\') return false;
    if (ch == '<' && i + 1u < raw.size() && raw[i + 1u] == '/') return false;
  }
  size_t trim = 0u;
  while (trim < raw.size() && raw[trim] == ' ') ++trim;
  if (trim == raw.size() || starts_with_utf8_bom_or_ws(raw.subspan(trim))) return false;
  const std::string_view sv(reinterpret_cast<const char*>(raw.data() + trim), raw.size() - trim);
  if (starts_with_ascii_ci(sv, "javascript:") || starts_with_ascii_ci(sv, "vbscript:")) return false;
  if (starts_with_ascii_ci(sv, "data:")) {
    std::string_view mime = sv.substr(5u);
    while (!mime.empty() && mime.front() == ' ') mime.remove_prefix(1u);
    if (starts_with_ascii_ci(mime, "text/html") || starts_with_ascii_ci(mime, "application/xhtml")) return false;
  }
  return true;
}

[[nodiscard]] inline bool validate_mask_stops(const uint8_t* bytes, size_t total_words, size_t hdr_words,
                                              uint32_t count) noexcept {
  if (count < NV_MASK_IMAGE_MIN_STOPS || count > NV_MASK_IMAGE_MAX_STOPS) return false;
  const size_t expected = hdr_words + static_cast<size_t>(count) * 2u;
  if (total_words != expected) return false;
  float prev = 0.0f;
  for (uint32_t i = 0u; i < count; ++i) {
    const float off = std::bit_cast<float>(nv_load_u32_le(bytes + (hdr_words + static_cast<size_t>(i) * 2u) * 4u));
    if (!std::isfinite(off) || off < 0.0f || off > 1.0f || off < prev) return false;
    prev = off;
  }
  return true;
}

}  // namespace detail

/// Validates and decodes an `nv.res.mask_image` payload with zero heap allocations.
/// Returns `std::nullopt` on any malformed tag, mode, reserved bits, non-finite geometry,
/// out-of-range/non-monotonic stops, trailing words, invalid UTF-8/padding, or unsafe URI.
[[nodiscard]] inline std::optional<MaskImageView> decode_mask_image(std::span<const uint8_t> bytes) noexcept {
  if ((bytes.size() & 3u) != 0u || bytes.size() < 4u) return std::nullopt;
  const size_t words = bytes.size() / 4u;
  const auto word = [&](size_t i) noexcept { return nv_load_u32_le(bytes.data() + i * 4u); };
  const auto fword = [&](size_t i) noexcept { return std::bit_cast<float>(word(i)); };

  const uint32_t hdr = word(0u);
  if ((hdr & NV_MASK_IMAGE_RESERVED_MASK) != 0u) return std::nullopt;
  const uint32_t mode = (hdr & NV_MASK_IMAGE_MODE_MASK) >> NV_MASK_IMAGE_MODE_SHIFT;
  if (mode > NV_MASK_MODE_MAX) return std::nullopt;
  const uint32_t tag = hdr & NV_MASK_IMAGE_TAG_MASK;

  MaskImageView out{};
  out.tag = static_cast<uint8_t>(tag);
  out.mode = static_cast<uint8_t>(mode);

  switch (tag) {
    case NV_MASK_IMAGE_TAG_LINEAR: {
      if (words < NV_MASK_IMAGE_LINEAR_HDR_WORDS) return std::nullopt;
      const float angle_deg = fword(1u);
      const uint32_t count = word(2u);
      if (!std::isfinite(angle_deg)) return std::nullopt;
      if (!detail::validate_mask_stops(bytes.data(), words, NV_MASK_IMAGE_LINEAR_HDR_WORDS, count)) return std::nullopt;
      out.angle_deg = angle_deg;
      out.stop_count = count;
      out.stops_bytes = bytes.data() + NV_MASK_IMAGE_LINEAR_HDR_WORDS * 4u;
      return out;
    }
    case NV_MASK_IMAGE_TAG_RADIAL: {
      if (words < NV_MASK_IMAGE_RADIAL_HDR_WORDS) return std::nullopt;
      const float cx = fword(1u), cy = fword(2u), rx = fword(3u), ry = fword(4u);
      const uint32_t count = word(5u);
      if (!std::isfinite(cx) || !std::isfinite(cy) || !std::isfinite(rx) || !std::isfinite(ry)) return std::nullopt;
      if (rx < 0.0f || ry < 0.0f) return std::nullopt;
      if (!detail::validate_mask_stops(bytes.data(), words, NV_MASK_IMAGE_RADIAL_HDR_WORDS, count)) return std::nullopt;
      out.cx = cx;
      out.cy = cy;
      out.rx = rx;
      out.ry = ry;
      out.stop_count = count;
      out.stops_bytes = bytes.data() + NV_MASK_IMAGE_RADIAL_HDR_WORDS * 4u;
      return out;
    }
    case NV_MASK_IMAGE_TAG_CONIC: {
      if (words < NV_MASK_IMAGE_CONIC_HDR_WORDS) return std::nullopt;
      const float cx = fword(1u), cy = fword(2u), start_rad = fword(3u);
      const uint32_t count = word(4u);
      if (!std::isfinite(cx) || !std::isfinite(cy) || !std::isfinite(start_rad)) return std::nullopt;
      if (!detail::validate_mask_stops(bytes.data(), words, NV_MASK_IMAGE_CONIC_HDR_WORDS, count)) return std::nullopt;
      out.cx = cx;
      out.cy = cy;
      out.start_angle_rad = start_rad;
      out.stop_count = count;
      out.stops_bytes = bytes.data() + NV_MASK_IMAGE_CONIC_HDR_WORDS * 4u;
      return out;
    }
    case NV_MASK_IMAGE_TAG_IMAGE: {
      if (words < NV_MASK_IMAGE_IMAGE_HDR_WORDS) return std::nullopt;
      const uint32_t byte_len = word(1u);
      if (byte_len == 0u || byte_len > NV_MASK_IMAGE_MAX_URI_BYTES) return std::nullopt;
      const size_t uri_words = (static_cast<size_t>(byte_len) + 3u) / 4u;
      if (words != size_t{NV_MASK_IMAGE_IMAGE_HDR_WORDS} + uri_words) return std::nullopt;
      const uint8_t* raw = bytes.data() + NV_MASK_IMAGE_IMAGE_HDR_WORDS * 4u;
      for (size_t pad = byte_len; pad < uri_words * 4u; ++pad) {
        if (raw[pad] != 0u) return std::nullopt;
      }
      if (!detail::is_valid_mask_uri(std::span<const uint8_t>(raw, byte_len))) return std::nullopt;
      out.uri = std::string_view(reinterpret_cast<const char*>(raw), byte_len);
      return out;
    }
    default:
      return std::nullopt;
  }
}

}  // namespace nv::host
