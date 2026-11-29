// Portable BCP-47 / POSIX locale parser and theme snapshot helpers shared by desktop SystemEnv leaves.
#pragma once

#include <nve/host/ascii.hpp>
#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace nve::system_env_cxx {

/// Packs `(r, g, b, a)` into NVE's `0xRRGGBBAA` accent color layout.
[[nodiscard]] constexpr uint32_t pack_rgba8(uint8_t r, uint8_t g, uint8_t b, uint8_t a = 0xFFu) noexcept {
  return (static_cast<uint32_t>(r) << 24u) | (static_cast<uint32_t>(g) << 16u) |
         (static_cast<uint32_t>(b) << 8u) | static_cast<uint32_t>(a);
}

/// Converts a Windows DWM `0xAARRGGBB` colorization value into NVE `0xRRGGBBAA`.
/// When `force_opaque` is true (default), sets alpha to `0xFF` so DWM glass translucency
/// does not wash out UI accent colors.
[[nodiscard]] constexpr uint32_t argb_to_rgba(uint32_t argb, bool force_opaque = true) noexcept {
  const uint8_t a = force_opaque ? uint8_t{0xFFu} : static_cast<uint8_t>((argb >> 24u) & 0xFFu);
  const uint8_t r = static_cast<uint8_t>((argb >> 16u) & 0xFFu);
  const uint8_t g = static_cast<uint8_t>((argb >> 8u) & 0xFFu);
  const uint8_t b = static_cast<uint8_t>(argb & 0xFFu);
  return pack_rgba8(r, g, b, a);
}

/// Clamps a font scale multiplier (`1.0` = 100%) to `[500, 4000]` in `x1000` units.
[[nodiscard]] inline uint16_t clamp_font_scale_x1000(double factor) noexcept {
  if (!std::isfinite(factor) || factor <= 0.0) return 1000u;
  const double scaled = std::round(factor * 1000.0);
  return static_cast<uint16_t>(std::clamp(scaled, 500.0, 4000.0));
}

/// Clamps a display scale factor (`1.0` = 96 DPI) to `[50, 800]` in `x100` units.
[[nodiscard]] inline uint16_t clamp_scale_factor_x100(double factor) noexcept {
  if (!std::isfinite(factor) || factor <= 0.0) return 100u;
  const double scaled = std::round(factor * 100.0);
  return static_cast<uint16_t>(std::clamp(scaled, 50.0, 800.0));
}

[[nodiscard]] inline bool theme_snapshots_equal(
    const nve::hybrid::RawThemeSnapshot& a, const nve::hybrid::RawThemeSnapshot& b) noexcept {
  return a.colorScheme == b.colorScheme && a.contrast == b.contrast &&
         a.reducedMotion == b.reducedMotion && a.reducedTransparency == b.reducedTransparency &&
         a.accentRgba == b.accentRgba && a.fontScaleX1000 == b.fontScaleX1000 &&
         a.scaleFactorX100 == b.scaleFactorX100;
}

[[nodiscard]] inline bool locale_snapshots_equal(
    const nve::hybrid::LocaleSnapshot& a, const nve::hybrid::LocaleSnapshot& b) noexcept {
  return a.tag == b.tag && a.language == b.language && a.region == b.region &&
         a.textDirection == b.textDirection && a.uses24hClock == b.uses24hClock &&
         a.timezone == b.timezone;
}

/// Parses a POSIX (`en_US.UTF-8`, `ar_EG@euro`) or BCP-47 (`en-US`, `he-IL`) locale string
/// into a normalized `LocaleSnapshot` matching `packages/modules/system-env/src/native.rs`.
[[nodiscard]] inline nve::hybrid::LocaleSnapshot parse_locale_tag(
    std::string_view raw, std::string_view timezone, bool uses_24h_clock) {
  auto trim = [](std::string_view s) noexcept {
    while (!s.empty() && (s.front() == ' ' || s.front() == '\t' || s.front() == '\r' || s.front() == '\n')) {
      s.remove_prefix(1u);
    }
    while (!s.empty() && (s.back() == ' ' || s.back() == '\t' || s.back() == '\r' || s.back() == '\n')) {
      s.remove_suffix(1u);
    }
    return s;
  };

  const std::string tz = timezone.empty() ? std::string("UTC") : std::string(timezone);
  const std::string_view trimmed = trim(raw);
  if (trimmed.empty() || nve::host::ascii_iequals(trimmed, "C") ||
      nve::host::ascii_iequals(trimmed, "POSIX")) {
    return nve::hybrid::LocaleSnapshot{
        .tag = "en-US",
        .language = "en",
        .region = "US",
        .textDirection = nve::hybrid::TextDirection::Ltr,
        .uses24hClock = uses_24h_clock,
        .timezone = tz,
    };
  }

  const size_t cut = trimmed.find_first_of(".@");
  const std::string_view core_sv = cut == std::string_view::npos ? trimmed : trimmed.substr(0u, cut);
  std::string core(core_sv);
  for (char& c : core) {
    if (c == '_') c = '-';
  }

  std::vector<std::string_view> parts;
  size_t pos = 0u;
  while (pos < core.size()) {
    const size_t dash = core.find('-', pos);
    const std::string_view part =
        dash == std::string::npos ? std::string_view(core).substr(pos)
                                  : std::string_view(core).substr(pos, dash - pos);
    if (!part.empty()) parts.push_back(part);
    if (dash == std::string::npos) break;
    pos = dash + 1u;
  }

  std::string language = "en";
  if (!parts.empty() && !parts[0].empty()) {
    language.clear();
    language.reserve(parts[0].size());
    for (const char c : parts[0]) {
      language.push_back(nve::host::ascii_lower(c));
    }
  }

  std::string region;
  for (size_t i = 1u; i < parts.size(); ++i) {
    const std::string_view p = parts[i];
    const bool is_alpha2 = p.size() == 2u && nve::host::ascii_alpha(p[0]) && nve::host::ascii_alpha(p[1]);
    const bool is_digit3 = p.size() == 3u && p[0] >= '0' && p[0] <= '9' && p[1] >= '0' && p[1] <= '9' &&
                           p[2] >= '0' && p[2] <= '9';
    if (is_alpha2 || is_digit3) {
      region.reserve(p.size());
      for (const char c : p) {
        region.push_back(c >= 'a' && c <= 'z' ? static_cast<char>(c - ('a' - 'A')) : c);
      }
      break;
    }
  }

  const std::string tag = region.empty() ? language : (language + "-" + region);

  auto is_rtl = [](std::string_view lang) noexcept {
    return lang == "ar" || lang == "he" || lang == "iw" || lang == "fa" || lang == "ur" ||
           lang == "ps" || lang == "yi" || lang == "dv";
  };

  return nve::hybrid::LocaleSnapshot{
      .tag = tag,
      .language = std::move(language),
      .region = std::move(region),
      .textDirection = is_rtl(tag.substr(0u, tag.find('-'))) ? nve::hybrid::TextDirection::Rtl
                                                             : nve::hybrid::TextDirection::Ltr,
      .uses24hClock = uses_24h_clock,
      .timezone = tz,
  };
}

}  // namespace nve::system_env_cxx
