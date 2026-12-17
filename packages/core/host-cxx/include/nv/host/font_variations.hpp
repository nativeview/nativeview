// NV host runtime: decoder, canonical encoder, and CSS/Pango formatters for `nv.res.font_variations`
// and `nv.res.font_features`, word-identical to `nativeview_tables::font_settings::FontSettings`:
//
//   nv.res.font_variations  [u32 count (<= 32), (u32 tag_be_u32, f32 value_bits)*]
//   nv.res.font_features    same words; every value is an exact integer in 0..=0xFFFF
//                           little-endian u32 words; printable ASCII tag bytes (0x20..=0x7E);
//                           strictly ascending tag_be_u32; finite value != -0.0 (0x80000000).
//
// Compiled paragraphs carry both kinds in one flat `NvFontSetting` slab
// (`NvTextParagraphView::font_settings`), sliced per run by `font_var_{off,len}` (axes) and
// `font_feat_{off,len}` (features).
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "api.h"
#include "xxh64.hpp"

namespace nv::host {

inline constexpr Key64 kFontVariationsKind = Key64::of("nv.res.font_variations");
static_assert(kFontVariationsKind.value == NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS_RESOURCE_KIND,
              "kFontVariationsKind must match generated NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS_RESOURCE_KIND");

inline constexpr Key64 kFontFeaturesKind = Key64::of("nv.res.font_features");
static_assert(kFontFeaturesKind.value == NV_TABLE_TYPOGRAPHY_FONT_FEATURES_RESOURCE_KIND,
              "kFontFeaturesKind must match generated NV_TABLE_TYPOGRAPHY_FONT_FEATURES_RESOURCE_KIND");

inline constexpr uint32_t kMaxFontVariationAxes = 32u;
/// Largest OpenType feature value (`u16` in `DWRITE_FONT_FEATURE` / `hb_feature_t` practice).
inline constexpr float kMaxFontFeatureValue = 65535.0f;

/// Single validated OpenType variable-font axis coordinate (`tag_be_u32`, `value`).
struct FontVariationAxis {
  uint32_t tag_be_u32 = 0u;  // big-endian FourCC (e.g. 'wght' = 0x77676874u)
  float value = 0.0f;        // finite coordinate; -0.0 canonicalized to +0.0

  [[nodiscard]] static constexpr bool is_valid_tag(uint32_t tag) noexcept {
    for (uint32_t shift = 0u; shift < 32u; shift += 8u) {
      const uint32_t b = (tag >> shift) & 0xFFu;
      if (b < 0x20u || b > 0x7Eu) return false;
    }
    return true;
  }

  [[nodiscard]] static constexpr std::optional<uint32_t> pack_tag(std::string_view tag) noexcept {
    if (tag.size() != 4u) return std::nullopt;
    uint32_t word = 0u;
    for (size_t i = 0u; i < 4u; ++i) {
      const auto b = static_cast<uint8_t>(tag[i]);
      if (b < 0x20u || b > 0x7Eu) return std::nullopt;
      word = (word << 8u) | uint32_t{b};
    }
    return word;
  }

  [[nodiscard]] constexpr std::array<char, 4> tag_chars() const noexcept {
    return {static_cast<char>((tag_be_u32 >> 24u) & 0xFFu), static_cast<char>((tag_be_u32 >> 16u) & 0xFFu),
            static_cast<char>((tag_be_u32 >> 8u) & 0xFFu), static_cast<char>(tag_be_u32 & 0xFFu)};
  }

  /// Packs tag in little-endian byte order matching DirectWrite `DWRITE_MAKE_FONT_AXIS_TAG(b0, b1, b2, b3)`.
  [[nodiscard]] constexpr uint32_t tag_le_u32() const noexcept {
    return ((tag_be_u32 >> 24u) & 0xFFu) | (((tag_be_u32 >> 16u) & 0xFFu) << 8u) |
           (((tag_be_u32 >> 8u) & 0xFFu) << 16u) | ((tag_be_u32 & 0xFFu) << 24u);
  }

  friend bool operator==(const FontVariationAxis&, const FontVariationAxis&) noexcept = default;
};

namespace detail {

[[nodiscard]] inline float canonical_variation_f32(float v) noexcept { return v == 0.0f ? 0.0f : v; }

inline void append_axis_float(std::string& out, float raw) {
  const float v = canonical_variation_f32(raw);
  char buf[32];
  const int n = std::snprintf(buf, sizeof(buf), "%.6g", static_cast<double>(v));
  if (n > 0) {
    const size_t len = std::min<size_t>(static_cast<size_t>(n), sizeof(buf) - 1u);
    for (size_t i = 0u; i < len; ++i) out.push_back(buf[i] == ',' ? '.' : buf[i]);
  } else {
    out.push_back('0');
  }
}

}  // namespace detail

/// Validates and decodes an `nv.res.font_variations` byte payload, matching Rust `FontVariations::validate`.
[[nodiscard]] inline std::optional<std::vector<FontVariationAxis>> decode_font_variations(
    std::span<const uint8_t> bytes) {
  constexpr uint32_t kNegZeroBits = 0x80000000u;
  if ((bytes.size() & 3u) != 0u || bytes.size() < 4u) return std::nullopt;
  const uint32_t count = nv_load_u32_le(bytes.data());
  if (count > kMaxFontVariationAxes) return std::nullopt;
  if (bytes.size() != (size_t{1u} + size_t{count} * 2u) * 4u) return std::nullopt;
  std::vector<FontVariationAxis> out;
  out.reserve(count);
  uint32_t prev_tag = 0u;
  for (uint32_t i = 0u; i < count; ++i) {
    const size_t off = (size_t{1u} + size_t{i} * 2u) * 4u;
    const uint32_t tag = nv_load_u32_le(bytes.data() + off);
    if (!FontVariationAxis::is_valid_tag(tag) || (i > 0u && tag <= prev_tag)) return std::nullopt;
    prev_tag = tag;
    const uint32_t val_bits = nv_load_u32_le(bytes.data() + off + 4u);
    if (val_bits == kNegZeroBits) return std::nullopt;
    const float val = std::bit_cast<float>(val_bits);
    if (!std::isfinite(val)) return std::nullopt;
    out.push_back(FontVariationAxis{tag, val});
  }
  return out;
}

/// Validates and decodes an `nv.res.font_features` payload: the `font_variations` wire format whose
/// values are exact integers in `0..=65535` (`value` holds the integer, e.g. `ss01 = 1`).
[[nodiscard]] inline std::optional<std::vector<FontVariationAxis>> decode_font_features(
    std::span<const uint8_t> bytes) {
  auto out = decode_font_variations(bytes);
  if (!out) return std::nullopt;
  for (const FontVariationAxis& f : *out) {
    if (f.value < 0.0f || f.value > kMaxFontFeatureValue || std::trunc(f.value) != f.value) return std::nullopt;
  }
  return out;
}

/// Canonicalizes and encodes `axes` into an `nv.res.font_variations` payload (skips invalid tags /
/// non-finite values, canonicalizes `-0.0` to `+0.0`, keeps last value on duplicates, caps at 32,
/// and sorts strictly ascending by `tag_be_u32`).
[[nodiscard]] inline std::vector<uint8_t> encode_font_variations(std::span<const FontVariationAxis> axes) {
  std::vector<FontVariationAxis> list;
  list.reserve(std::min<size_t>(axes.size(), kMaxFontVariationAxes));
  for (const FontVariationAxis& raw : axes) {
    if (!FontVariationAxis::is_valid_tag(raw.tag_be_u32) || !std::isfinite(raw.value)) continue;
    const float v = detail::canonical_variation_f32(raw.value);
    const auto it = std::find_if(list.begin(), list.end(),
                                 [tag = raw.tag_be_u32](const FontVariationAxis& a) { return a.tag_be_u32 == tag; });
    if (it != list.end()) {
      it->value = v;
    } else if (list.size() < kMaxFontVariationAxes) {
      list.push_back(FontVariationAxis{raw.tag_be_u32, v});
    }
  }
  std::sort(list.begin(), list.end(),
            [](const FontVariationAxis& a, const FontVariationAxis& b) { return a.tag_be_u32 < b.tag_be_u32; });
  std::vector<uint8_t> out;
  out.reserve((size_t{1u} + list.size() * 2u) * 4u);
  auto put = [&out](uint32_t w) {
    for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(w >> s));
  };
  put(static_cast<uint32_t>(list.size()));
  for (const FontVariationAxis& a : list) {
    put(a.tag_be_u32);
    put(std::bit_cast<uint32_t>(a.value));
  }
  return out;
}

/// Formats `axes` as a CSS `font-variation-settings` value (`"normal"` when empty), escaping `\`
/// and `"` inside quoted tags per CSS Syntax Level 3.
[[nodiscard]] inline std::string format_font_variations_css(std::span<const FontVariationAxis> axes) {
  std::string out;
  bool wrote = false;
  for (const FontVariationAxis& a : axes) {
    if (!FontVariationAxis::is_valid_tag(a.tag_be_u32) || !std::isfinite(a.value)) continue;
    if (wrote) out += ", ";
    wrote = true;
    out.push_back('"');
    for (const char ch : a.tag_chars()) {
      if (ch == '\\') out += "\\\\";
      else if (ch == '"') out += "\\\"";
      else out.push_back(ch);
    }
    out += "\" ";
    detail::append_axis_float(out, a.value);
  }
  if (!wrote) return "normal";
  return out;
}

/// Formats `axes` for Pango `pango_font_description_set_variations` (`TAG=VAL,TAG2=VAL2`; empty
/// string when no finite axes are set). Quotes tags containing `=`, spaces, or one quote char;
/// skips tags containing `,` or both `'` and `"` (which Pango cannot represent uncorrupted).
[[nodiscard]] inline std::string format_font_variations_pango(std::span<const FontVariationAxis> axes) {
  std::string out;
  bool wrote = false;
  for (const FontVariationAxis& a : axes) {
    if (!FontVariationAxis::is_valid_tag(a.tag_be_u32) || !std::isfinite(a.value)) continue;
    const auto chars = a.tag_chars();
    const bool has_sq = std::find(chars.begin(), chars.end(), '\'') != chars.end();
    const bool has_dq = std::find(chars.begin(), chars.end(), '"') != chars.end();
    if (std::find(chars.begin(), chars.end(), ',') != chars.end() || (has_sq && has_dq)) continue;
    if (wrote) out.push_back(',');
    wrote = true;
    const bool needs_quote =
        has_sq || has_dq || std::any_of(chars.begin(), chars.end(), [](char c) { return c == ' ' || c == '='; });
    if (needs_quote) {
      const char q = has_sq ? '"' : '\'';
      out.push_back(q);
      out.append(chars.data(), 4u);
      out.push_back(q);
    } else {
      out.append(chars.data(), 4u);
    }
    out.push_back('=');
    detail::append_axis_float(out, a.value);
  }
  return out;
}

namespace detail {

[[nodiscard]] inline std::vector<FontVariationAxis> slab_slice(const NvTextParagraphView& p, size_t off, size_t len) {
  std::vector<FontVariationAxis> out;
  if (p.font_settings == nullptr || len == 0u) return out;
  if (off > p.font_setting_count || len > p.font_setting_count - off) return out;
  out.reserve(len);
  for (size_t i = 0u; i < len; ++i) {
    const NvFontSetting& a = p.font_settings[off + i];
    if (FontVariationAxis::is_valid_tag(a.tag) && std::isfinite(a.value)) {
      out.push_back(FontVariationAxis{a.tag, a.value == 0.0f ? 0.0f : a.value});
    }
  }
  return out;
}

}  // namespace detail

/// Copies `run`'s compiled variation axes from `paragraph`'s settings slab into validated records.
[[nodiscard]] inline std::vector<FontVariationAxis> run_variations(const NvTextParagraphView& p,
                                                                   const NvTextRun& r) {
  return detail::slab_slice(p, r.font_var_off, r.font_var_len);
}

/// Copies `run`'s compiled OpenType features (`value` = feature value) from `paragraph`'s settings slab.
[[nodiscard]] inline std::vector<FontVariationAxis> run_features(const NvTextParagraphView& p, const NvTextRun& r) {
  return detail::slab_slice(p, r.font_feat_off, r.font_feat_len);
}

/// Owned paragraph view with per-run `NvTextRun::font_variations` / `font_features` resource IDs
/// resolved into one flat `NvFontSetting` slab (`view.font_settings`, sliced by
/// `run.font_var_{off,len}` / `run.font_feat_{off,len}`).
struct ResolvedParagraphVariations {
  NvTextParagraphView view{};
  std::vector<NvTextRun> runs;
  std::vector<NvFontSetting> axes;  // variations and features of every run
  bool any_variations = false;      // some run has axes or features
};

template <class LookupFn>
[[nodiscard]] inline ResolvedParagraphVariations resolve_paragraph_variations(
    const NvTextParagraphView& para, LookupFn&& lookup_bytes) {
  ResolvedParagraphVariations out;
  out.view = para;
  if (para.runs == nullptr || para.run_count == 0u) return out;
  out.runs.assign(para.runs, para.runs + para.run_count);
  const auto append = [&](uint32_t res, auto&& decode, uint16_t& off, uint16_t& len) {
    off = 0u;
    len = 0u;
    if (res == 0u) return;
    if (auto dec = decode(lookup_bytes(res)); dec && !dec->empty()) {
      if (out.axes.size() + dec->size() <= std::numeric_limits<uint16_t>::max()) {
        off = static_cast<uint16_t>(out.axes.size());
        len = static_cast<uint16_t>(dec->size());
        for (const FontVariationAxis& a : *dec) out.axes.push_back(NvFontSetting{a.tag_be_u32, a.value});
        out.any_variations = true;
      }
    }
  };
  for (NvTextRun& r : out.runs) {
    append(r.font_variations, [](std::span<const uint8_t> b) { return decode_font_variations(b); }, r.font_var_off,
           r.font_var_len);
    append(r.font_features, [](std::span<const uint8_t> b) { return decode_font_features(b); }, r.font_feat_off,
           r.font_feat_len);
  }
  out.view.runs = out.runs.data();
  out.view.font_settings = out.axes.empty() ? nullptr : out.axes.data();
  out.view.font_setting_count = static_cast<uint32_t>(out.axes.size());
  return out;
}

}  // namespace nv::host
