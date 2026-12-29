// Portable BCP-47 / POSIX locale parser and theme snapshot helpers shared by desktop SystemEnv leaves.
#pragma once

#include <nv/host/ascii.hpp>
#include <nv/system_env/SystemEnvHybridSpec.generated.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace nv::system_env_cxx {

/// Packs `(r, g, b, a)` into NV's `0xRRGGBBAA` accent color layout.
[[nodiscard]] constexpr uint32_t pack_rgba8(uint8_t r, uint8_t g, uint8_t b, uint8_t a = 0xFFu) noexcept {
  return (static_cast<uint32_t>(r) << 24u) | (static_cast<uint32_t>(g) << 16u) |
         (static_cast<uint32_t>(b) << 8u) | static_cast<uint32_t>(a);
}

/// Packs normalized `[0, 1]` channels into `0xRRGGBBAA` (non-finite channels count as `0`).
[[nodiscard]] inline uint32_t pack_rgba_norm(double r, double g, double b, double a) noexcept {
  const auto chan = [](double v) noexcept {
    const double clamped = std::clamp(std::isfinite(v) ? v : 0.0, 0.0, 1.0);
    return static_cast<uint8_t>(std::lround(clamped * 255.0));
  };
  return pack_rgba8(chan(r), chan(g), chan(b), chan(a));
}

/// Converts a Windows DWM `0xAARRGGBB` colorization value into NV `0xRRGGBBAA`.
/// When `force_opaque` is true (default), sets alpha to `0xFF` so DWM glass translucency
/// does not wash out UI accent colors.
[[nodiscard]] constexpr uint32_t argb_to_rgba(uint32_t argb, bool force_opaque = true) noexcept {
  const uint8_t a = force_opaque ? uint8_t{0xFFu} : static_cast<uint8_t>((argb >> 24u) & 0xFFu);
  const uint8_t r = static_cast<uint8_t>((argb >> 16u) & 0xFFu);
  const uint8_t g = static_cast<uint8_t>((argb >> 8u) & 0xFFu);
  const uint8_t b = static_cast<uint8_t>(argb & 0xFFu);
  return pack_rgba8(r, g, b, a);
}

/// `round(factor * unit)` clamped to `[min_val, max_val]`; `fallback` when `factor` or `unit` is
/// not a finite positive number or `min_val > max_val`.
[[nodiscard]] inline uint16_t clamp_u16_range(
    double factor, double unit, uint16_t min_val, uint16_t max_val, uint16_t fallback) noexcept {
  if (!std::isfinite(factor) || factor <= 0.0 || !std::isfinite(unit) || unit <= 0.0 || min_val > max_val) {
    return fallback;
  }
  const double scaled = factor * unit;
  if (!std::isfinite(scaled)) return max_val;
  return static_cast<uint16_t>(
      std::clamp(std::round(scaled), static_cast<double>(min_val), static_cast<double>(max_val)));
}

/// Clamps a font scale multiplier (`1.0` = 100%) to `[500, 3500]` in `x1000` units.
[[nodiscard]] inline uint16_t clamp_font_scale_x1000(double factor) noexcept {
  return clamp_u16_range(factor, 1000.0, 500u, 3500u, 1000u);
}

/// Clamps a display scale factor (`1.0` = 96 DPI) to `[50, 800]` in `x100` units.
[[nodiscard]] inline uint16_t clamp_scale_factor_x100(double factor) noexcept {
  return clamp_u16_range(factor, 100.0, 50u, 800u, 100u);
}

[[nodiscard]] inline bool theme_snapshots_equal(
    const nv::hybrid::RawThemeSnapshot& a, const nv::hybrid::RawThemeSnapshot& b) noexcept {
  return a.colorScheme == b.colorScheme && a.contrast == b.contrast &&
         a.reducedMotion == b.reducedMotion && a.reducedTransparency == b.reducedTransparency &&
         a.accentRgba == b.accentRgba && a.fontScaleX1000 == b.fontScaleX1000 &&
         a.scaleFactorX100 == b.scaleFactorX100;
}

[[nodiscard]] inline bool locale_snapshots_equal(
    const nv::hybrid::LocaleSnapshot& a, const nv::hybrid::LocaleSnapshot& b) noexcept {
  return a.tag == b.tag && a.language == b.language && a.region == b.region &&
         a.textDirection == b.textDirection && a.uses24hClock == b.uses24hClock &&
         a.timezone == b.timezone;
}

/// Parses a POSIX (`en_US.UTF-8`, `ar_EG@euro`) or BCP-47 (`en-US`, `he-IL`) locale string
/// into a normalized `LocaleSnapshot` matching `packages/modules/system-env/src/native.rs`.
[[nodiscard]] inline nv::hybrid::LocaleSnapshot parse_locale_tag(
    std::string_view raw, std::string_view timezone, bool uses_24h_clock) {
  const std::string tz = timezone.empty() ? std::string("UTC") : std::string(timezone);
  const std::string_view trimmed = nv::host::ascii_trim_ws(raw);
  if (trimmed.empty() || nv::host::ascii_iequals(trimmed, "C") ||
      nv::host::ascii_iequals(trimmed, "POSIX")) {
    return nv::hybrid::LocaleSnapshot{
        .tag = "en-US",
        .language = "en",
        .region = "US",
        .textDirection = nv::hybrid::TextDirection::Ltr,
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
  if (!parts.empty() && !parts[0].empty()) language = nv::host::ascii_to_lower(parts[0]);

  std::string region;
  for (size_t i = 1u; i < parts.size(); ++i) {
    const std::string_view p = parts[i];
    const bool is_alpha2 = p.size() == 2u && nv::host::ascii_alpha(p[0]) && nv::host::ascii_alpha(p[1]);
    const bool is_digit3 = p.size() == 3u && nv::host::ascii_digit(p[0]) && nv::host::ascii_digit(p[1]) &&
                           nv::host::ascii_digit(p[2]);
    if (is_alpha2 || is_digit3) {
      region = nv::host::ascii_to_upper(p);
      break;
    }
  }

  const std::string tag = region.empty() ? language : (language + "-" + region);

  auto is_rtl = [](std::string_view lang) noexcept {
    return lang == "ar" || lang == "he" || lang == "iw" || lang == "fa" || lang == "ur" ||
           lang == "ps" || lang == "yi" || lang == "dv";
  };

  return nv::hybrid::LocaleSnapshot{
      .tag = tag,
      .language = std::move(language),
      .region = std::move(region),
      .textDirection = is_rtl(tag.substr(0u, tag.find('-'))) ? nv::hybrid::TextDirection::Rtl
                                                             : nv::hybrid::TextDirection::Ltr,
      .uses24hClock = uses_24h_clock,
      .timezone = tz,
  };
}

/// Converts raw C-ABI color-scheme/contrast bytes into `RawThemeSnapshot`.
[[nodiscard]] inline nv::hybrid::RawThemeSnapshot make_raw_theme_snapshot(
    uint8_t color_scheme,
    uint8_t contrast,
    uint8_t reduced_motion,
    uint8_t reduced_transparency,
    uint32_t accent_rgba,
    uint16_t font_scale_x1000,
    uint16_t scale_factor_x100) noexcept {
  nv::hybrid::RawThemeSnapshot snap{};
  snap.colorScheme = color_scheme == 2u ? nv::hybrid::RawColorScheme::Dark
                     : color_scheme == 1u ? nv::hybrid::RawColorScheme::Light
                                          : nv::hybrid::RawColorScheme::Unspecified;
  snap.contrast = contrast == 1u ? nv::hybrid::RawContrastLevel::High
                                 : nv::hybrid::RawContrastLevel::Standard;
  snap.reducedMotion = reduced_motion != 0u;
  snap.reducedTransparency = reduced_transparency != 0u;
  snap.accentRgba = accent_rgba;
  snap.fontScaleX1000 = font_scale_x1000;
  snap.scaleFactorX100 = scale_factor_x100;
  return snap;
}

/// C-ABI locale callback adapter populating a `LocaleSnapshot*` via `parse_locale_tag`.
inline void locale_snapshot_from_raw_cb(
    void* ctx,
    const uint8_t* raw_tag,
    size_t raw_len,
    const uint8_t* tz,
    size_t tz_len,
    uint8_t uses_24h) {
  auto* dst = static_cast<nv::hybrid::LocaleSnapshot*>(ctx);
  *dst = parse_locale_tag(
      std::string_view(reinterpret_cast<const char*>(raw_tag), raw_len),
      std::string_view(reinterpret_cast<const char*>(tz), tz_len),
      uses_24h != 0u);
}

/// Deduplicates and pushes a retained snapshot (`theme_changed` / `locale_changed`) outside `mu`.
template <typename Snapshot, typename EqFn, typename PushFn>
inline int32_t push_snapshot_if_changed(
    std::mutex& mu,
    std::optional<Snapshot>& cached,
    const NvDirectEventSink& stored_sink,
    const NvSurfaceToken& stored_target,
    const Snapshot& next,
    bool force,
    EqFn&& equal_fn,
    PushFn&& push_fn) {
  NvDirectEventSink sink{nullptr, nullptr};
  NvSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(mu);
    if (!force && cached.has_value() && equal_fn(*cached, next)) return NV_MOD_OK;
    cached = next;
    sink = stored_sink;
    target = stored_target;
  }
  if (sink.emit_fn == nullptr) return NV_MOD_OK;
  return push_fn(sink, target, next);
}

/// Deduplicates and pushes a retained `theme_changed` snapshot outside `mu`.
inline int32_t push_theme_if_changed(
    std::mutex& mu,
    std::optional<nv::hybrid::RawThemeSnapshot>& cached,
    const NvDirectEventSink& stored_sink,
    const NvSurfaceToken& stored_target,
    const nv::hybrid::RawThemeSnapshot& snap,
    bool force) {
  return push_snapshot_if_changed(
      mu, cached, stored_sink, stored_target, snap, force, theme_snapshots_equal,
      nv::hybrid::SystemEnvHostRegistration::pushThemeChanged);
}

/// Deduplicates and pushes a retained `locale_changed` snapshot outside `mu`.
inline int32_t push_locale_if_changed(
    std::mutex& mu,
    std::optional<nv::hybrid::LocaleSnapshot>& cached,
    const NvDirectEventSink& stored_sink,
    const NvSurfaceToken& stored_target,
    const nv::hybrid::LocaleSnapshot& loc,
    bool force) {
  return push_snapshot_if_changed(
      mu, cached, stored_sink, stored_target, loc, force, locale_snapshots_equal,
      nv::hybrid::SystemEnvHostRegistration::pushLocaleChanged);
}

/// Updates a validated positive finite `state.scale_factor` under `state.mu`; returns true if updated.
template <typename State>
[[nodiscard]] inline bool update_scale_factor(State& state, double scale_factor) {
  if (!std::isfinite(scale_factor) || scale_factor <= 0.0) return false;
  std::lock_guard<std::mutex> lock(state.mu);
  state.scale_factor = scale_factor;
  return true;
}

}  // namespace nv::system_env_cxx
