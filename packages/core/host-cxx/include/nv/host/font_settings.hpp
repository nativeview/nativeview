// NV host runtime: decoder, canonical encoder, and CSS/Pango formatters for the OpenType settings
// resources `nv.res.font_variations` (axes) and `nv.res.font_features` (features), word-identical to
// `nativeview_tables::font_settings::{FontVariations, FontFeatures}` (one wire format):
//
//   [u32 count (<= 32), (u32 tag_be_u32, f32 value_bits)*]
//   little-endian u32 words; printable ASCII tag bytes (0x20..=0x7E); strictly ascending
//   tag_be_u32; finite value != -0.0 (0x80000000); feature values are integers 0..=65535.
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
#include "text_res.hpp"
#include "xxh64.hpp"

namespace nv::host {

inline constexpr Key64 kFontVariationsKind = Key64::of("nv.res.font_variations");
static_assert(kFontVariationsKind.value == NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS_RESOURCE_KIND,
              "kFontVariationsKind must match generated NV_TABLE_TYPOGRAPHY_FONT_VARIATIONS_RESOURCE_KIND");
inline constexpr Key64 kFontFeaturesKind = Key64::of("nv.res.font_features");
static_assert(kFontFeaturesKind.value == NV_TABLE_TYPOGRAPHY_FONT_FEATURES_RESOURCE_KIND,
              "kFontFeaturesKind must match generated NV_TABLE_TYPOGRAPHY_FONT_FEATURES_RESOURCE_KIND");

inline constexpr uint32_t kMaxFontSettings = 32u;
inline constexpr float kMaxFontFeatureValue = 65535.0f;

/// Single validated OpenType setting: a variable-font axis coordinate or a feature value.
struct FontSetting {
  uint32_t tag_be_u32 = 0u;  // big-endian FourCC (e.g. 'wght' = 0x77676874u, 'tnum' = 0x746E756Du)
  float value = 0.0f;        // finite; -0.0 canonicalized to +0.0; integral for features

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

  friend bool operator==(const FontSetting&, const FontSetting&) noexcept = default;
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

/// Validates and decodes an `nv.res.font_variations` / `nv.res.font_features` byte payload,
/// matching Rust `FontSettings::validate` (`features` additionally requires integral values).
[[nodiscard]] inline std::optional<std::vector<FontSetting>> decode_font_settings(
    std::span<const uint8_t> bytes, bool features = false) {
  constexpr uint32_t kNegZeroBits = 0x80000000u;
  if ((bytes.size() & 3u) != 0u || bytes.size() < 4u) return std::nullopt;
  const uint32_t count = nv_load_u32_le(bytes.data());
  if (count > kMaxFontSettings) return std::nullopt;
  if (bytes.size() != (size_t{1u} + size_t{count} * 2u) * 4u) return std::nullopt;
  std::vector<FontSetting> out;
  out.reserve(count);
  uint32_t prev_tag = 0u;
  for (uint32_t i = 0u; i < count; ++i) {
    const size_t off = (size_t{1u} + size_t{i} * 2u) * 4u;
    const uint32_t tag = nv_load_u32_le(bytes.data() + off);
    if (!FontSetting::is_valid_tag(tag) || (i > 0u && tag <= prev_tag)) return std::nullopt;
    prev_tag = tag;
    const uint32_t val_bits = nv_load_u32_le(bytes.data() + off + 4u);
    if (val_bits == kNegZeroBits) return std::nullopt;
    const float val = std::bit_cast<float>(val_bits);
    if (!std::isfinite(val)) return std::nullopt;
    if (features && (val < 0.0f || val > kMaxFontFeatureValue || std::trunc(val) != val)) return std::nullopt;
    out.push_back(FontSetting{tag, val});
  }
  return out;
}

/// Canonicalizes and encodes `axes` into an `nv.res.font_variations` / `nv.res.font_features` payload (skips invalid tags /
/// non-finite values, canonicalizes `-0.0` to `+0.0`, keeps last value on duplicates, caps at 32,
/// and sorts strictly ascending by `tag_be_u32`).
[[nodiscard]] inline std::vector<uint8_t> encode_font_settings(std::span<const FontSetting> axes) {
  std::vector<FontSetting> list;
  list.reserve(std::min<size_t>(axes.size(), kMaxFontSettings));
  for (const FontSetting& raw : axes) {
    if (!FontSetting::is_valid_tag(raw.tag_be_u32) || !std::isfinite(raw.value)) continue;
    const float v = detail::canonical_variation_f32(raw.value);
    const auto it = std::find_if(list.begin(), list.end(),
                                 [tag = raw.tag_be_u32](const FontSetting& a) { return a.tag_be_u32 == tag; });
    if (it != list.end()) {
      it->value = v;
    } else if (list.size() < kMaxFontSettings) {
      list.push_back(FontSetting{raw.tag_be_u32, v});
    }
  }
  std::sort(list.begin(), list.end(),
            [](const FontSetting& a, const FontSetting& b) { return a.tag_be_u32 < b.tag_be_u32; });
  std::vector<uint8_t> out;
  out.reserve((size_t{1u} + list.size() * 2u) * 4u);
  auto put = [&out](uint32_t w) {
    for (uint32_t s = 0u; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(w >> s));
  };
  put(static_cast<uint32_t>(list.size()));
  for (const FontSetting& a : list) {
    put(a.tag_be_u32);
    put(std::bit_cast<uint32_t>(a.value));
  }
  return out;
}

/// Formats settings as a CSS `font-variation-settings` / `font-feature-settings` value (`"normal"`
/// when empty), escaping `\` and `"` inside quoted tags per CSS Syntax Level 3. Pango's
/// `pango_attr_font_features_new` takes the same syntax.
[[nodiscard]] inline std::string format_font_settings_css(std::span<const FontSetting> axes) {
  std::string out;
  bool wrote = false;
  for (const FontSetting& a : axes) {
    if (!FontSetting::is_valid_tag(a.tag_be_u32) || !std::isfinite(a.value)) continue;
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
[[nodiscard]] inline std::string format_font_variations_pango(std::span<const FontSetting> axes) {
  std::string out;
  bool wrote = false;
  for (const FontSetting& a : axes) {
    if (!FontSetting::is_valid_tag(a.tag_be_u32) || !std::isfinite(a.value)) continue;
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

[[nodiscard]] inline std::vector<FontSetting> slab_settings(const NvTextParagraphView& p, size_t off, size_t len) {
  std::vector<FontSetting> out;
  if (p.font_settings == nullptr || len == 0u || off > p.font_setting_count || len > p.font_setting_count - off) {
    return out;
  }
  out.reserve(len);
  for (size_t i = 0u; i < len; ++i) {
    const NvFontSetting& a = p.font_settings[off + i];
    if (FontSetting::is_valid_tag(a.tag) && std::isfinite(a.value)) {
      out.push_back(FontSetting{a.tag, a.value == 0.0f ? 0.0f : a.value});
    }
  }
  return out;
}

}  // namespace detail

/// `run`'s compiled variation axes in `p.font_settings`.
[[nodiscard]] inline std::vector<FontSetting> run_variations(const NvTextParagraphView& p, const NvTextRun& r) {
  return detail::slab_settings(p, r.font_var_off, r.font_var_len);
}

/// `run`'s compiled OpenType features in `p.font_settings`.
[[nodiscard]] inline std::vector<FontSetting> run_features(const NvTextParagraphView& p, const NvTextRun& r) {
  return detail::slab_settings(p, r.font_feat_off, r.font_feat_len);
}

/// Owned paragraph view whose runs' `font_variations`, `font_features`, and `font_family`
/// resource IDs are resolved into flat owned pools (`view.font_settings`, `view.font_families_slab`),
/// for scene paragraphs that carry resource IDs without pre-resolved slabs.
/// Uses `std::vector<uint8_t>` (never SSO `std::string`) so moving never invalidates
/// `view.font_families_slab.ptr`.
struct ResolvedParagraphFontSettings {
  NvTextParagraphView view{};
  std::vector<NvTextRun> runs;
  std::vector<NvFontSetting> settings;
  std::vector<uint8_t> families;
};

template <class LookupFn>
[[nodiscard]] inline ResolvedParagraphFontSettings resolve_paragraph_font_settings(const NvTextParagraphView& para,
                                                                                   LookupFn&& lookup_bytes) {
  ResolvedParagraphFontSettings out;
  out.view = para;
  if (para.runs == nullptr || para.run_count == 0u) return out;
  out.runs.assign(para.runs, para.runs + para.run_count);
  auto pool = [&](uint32_t id, const Key64 kind, bool features, uint16_t& off, uint16_t& len) {
    off = 0u;
    len = 0u;
    if (id == 0u) return;
    const auto dec = decode_font_settings(lookup_bytes(id, kind), features);
    if (!dec || dec->empty() || out.settings.size() + dec->size() > std::numeric_limits<uint16_t>::max()) return;
    off = static_cast<uint16_t>(out.settings.size());
    len = static_cast<uint16_t>(dec->size());
    for (const FontSetting& a : *dec) out.settings.push_back(NvFontSetting{a.tag_be_u32, a.value});
  };
  bool any_res_family = false;
  for (const NvTextRun& r : out.runs) {
    if (r.font_family != 0u) {
      any_res_family = true;
      break;
    }
  }
  const std::string_view orig_families =
      (para.font_families_slab.ptr != nullptr && para.font_families_slab.len > 0u)
          ? std::string_view(reinterpret_cast<const char*>(para.font_families_slab.ptr), para.font_families_slab.len)
          : std::string_view{};
  for (NvTextRun& r : out.runs) {
    pool(r.font_variations, kFontVariationsKind, false, r.font_var_off, r.font_var_len);
    pool(r.font_features, kFontFeaturesKind, true, r.font_feat_off, r.font_feat_len);
    if (any_res_family) {
      std::string_view fam;
      if (r.font_family != 0u) {
        fam = decode_text_res(lookup_bytes(r.font_family, kTextResKind)).value_or(std::string_view{});
      } else if (r.font_family_len > 0u && r.font_family_off <= orig_families.size() &&
                 r.font_family_len <= orig_families.size() - r.font_family_off) {
        fam = orig_families.substr(r.font_family_off, r.font_family_len);
      }
      if (fam.empty()) {
        r.font_family_off = 0u;
        r.font_family_len = 0u;
      } else {
        r.font_family_off = static_cast<uint32_t>(out.families.size());
        r.font_family_len = static_cast<uint32_t>(fam.size());
        const auto* ptr = reinterpret_cast<const uint8_t*>(fam.data());
        out.families.insert(out.families.end(), ptr, ptr + fam.size());
      }
    }
  }
  out.view.runs = out.runs.data();
  out.view.font_settings = out.settings.empty() ? nullptr : out.settings.data();
  out.view.font_setting_count = static_cast<uint32_t>(out.settings.size());
  if (any_res_family) {
    out.view.font_families_slab = NvStrSlice{
        out.families.empty() ? nullptr : out.families.data(),
        out.families.size(),
    };
  }
  return out;
}

}  // namespace nv::host
