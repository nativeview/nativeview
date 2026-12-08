// Shared snapshot formatting, invariant validation, and generated wire event decoding
// for the Qt 6 and GTK4 `nativeview-system-env` standalone showcases.
#pragma once

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <optional>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>

#include <nv/system_env/SystemEnvHybridSpec.generated.hpp>
#include <nv/system_env/locale_parser.hpp>

namespace nv::system_env::showcase {

inline constexpr NvSurfaceToken kSurface{1u, 1u};

inline const char* color_scheme_name(nv::hybrid::RawColorScheme scheme) noexcept {
  switch (scheme) {
    case nv::hybrid::RawColorScheme::Unspecified: return "Unspecified";
    case nv::hybrid::RawColorScheme::Light: return "Light";
    case nv::hybrid::RawColorScheme::Dark: return "Dark";
  }
  return "Invalid";
}

inline const char* contrast_name(nv::hybrid::RawContrastLevel level) noexcept {
  switch (level) {
    case nv::hybrid::RawContrastLevel::Standard: return "Standard";
    case nv::hybrid::RawContrastLevel::High: return "High";
  }
  return "Invalid";
}

inline const char* text_direction_name(nv::hybrid::TextDirection dir) noexcept {
  switch (dir) {
    case nv::hybrid::TextDirection::Ltr: return "LTR";
    case nv::hybrid::TextDirection::Rtl: return "RTL";
  }
  return "Invalid";
}

inline std::string format_rgba_hex(uint32_t rgba) {
  char buf[16]{};
  std::snprintf(buf, sizeof(buf), "#%08X", rgba);
  return std::string(buf);
}

inline std::string format_scale(double value) {
  char buf[32]{};
  std::snprintf(buf, sizeof(buf), "%.2fx", value);
  return std::string(buf);
}

inline std::string format_theme_summary(const nv::hybrid::RawThemeSnapshot& snap) {
  const double font_scale = static_cast<double>(snap.fontScaleX1000) / 1000.0;
  const double dpr = static_cast<double>(snap.scaleFactorX100) / 100.0;
  return std::string("scheme=") + color_scheme_name(snap.colorScheme) +
         ", contrast=" + contrast_name(snap.contrast) +
         ", reducedMotion=" + (snap.reducedMotion ? "true" : "false") +
         ", reducedTransparency=" + (snap.reducedTransparency ? "true" : "false") +
         ", accent=" + format_rgba_hex(snap.accentRgba) +
         ", fontScale=" + format_scale(font_scale) +
         ", dpr=" + format_scale(dpr);
}

inline std::string format_locale_summary(const nv::hybrid::LocaleSnapshot& loc) {
  return "tag=" + loc.tag +
         ", lang=" + loc.language +
         ", region=" + (loc.region.empty() ? std::string("(none)") : loc.region) +
         ", dir=" + text_direction_name(loc.textDirection) +
         ", clock=" + (loc.uses24hClock ? "24h" : "12h") +
         ", tz=" + loc.timezone;
}

inline std::string format_snapshot_panel(
    const nv::hybrid::RawThemeSnapshot& theme,
    const nv::hybrid::LocaleSnapshot& loc,
    double refresh_hz = 0.0) {
  const double font_scale = static_cast<double>(theme.fontScaleX1000) / 1000.0;
  const double dpr = static_cast<double>(theme.scaleFactorX100) / 100.0;
  std::string out;
  out += "Color Scheme:         " + std::string(color_scheme_name(theme.colorScheme)) + "\n";
  out += "Contrast:             " + std::string(contrast_name(theme.contrast)) + "\n";
  out += "Reduced Motion:       " + std::string(theme.reducedMotion ? "true" : "false") + "\n";
  out += "Reduced Transparency: " + std::string(theme.reducedTransparency ? "true" : "false") + "\n";
  out += "Accent RGBA:          " + format_rgba_hex(theme.accentRgba) + "\n";
  out += "Font Scale:           " + format_scale(font_scale) +
         " (" + std::to_string(theme.fontScaleX1000) + "/1000)\n";
  out += "Display Scale (DPR):  " + format_scale(dpr) +
         " (" + std::to_string(theme.scaleFactorX100) + "/100)\n";
  if (std::isfinite(refresh_hz) && refresh_hz > 0.0) {
    char hz_buf[32]{};
    std::snprintf(hz_buf, sizeof(hz_buf), "%.1f Hz", refresh_hz);
    out += "Refresh Rate:         " + std::string(hz_buf) + "\n";
  }
  out += "Locale Tag:           " + loc.tag + "\n";
  out += "Language / Region:    " + loc.language + " / " +
         (loc.region.empty() ? std::string("(none)") : loc.region) + "\n";
  out += "Text Direction:       " + std::string(text_direction_name(loc.textDirection)) + "\n";
  out += "Clock Format:         " + std::string(loc.uses24hClock ? "24-hour" : "12-hour") + "\n";
  out += "Timezone:             " + loc.timezone;
  return out;
}

inline bool validate_theme_snapshot(
    const nv::hybrid::RawThemeSnapshot& snap, std::string* err = nullptr) {
  if (!nv::hybrid::is_valid_RawColorScheme(
          static_cast<NvHybridRawColorScheme>(snap.colorScheme))) {
    if (err != nullptr) *err = "invalid RawColorScheme discriminant";
    return false;
  }
  if (!nv::hybrid::is_valid_RawContrastLevel(
          static_cast<NvHybridRawContrastLevel>(snap.contrast))) {
    if (err != nullptr) *err = "invalid RawContrastLevel discriminant";
    return false;
  }
  const double font_scale = static_cast<double>(snap.fontScaleX1000) / 1000.0;
  if (!std::isfinite(font_scale) || snap.fontScaleX1000 < 500u || snap.fontScaleX1000 > 3500u) {
    if (err != nullptr) *err = "fontScaleX1000 out of [500, 3500]";
    return false;
  }
  const double dpr = static_cast<double>(snap.scaleFactorX100) / 100.0;
  if (!std::isfinite(dpr) || snap.scaleFactorX100 < 50u || snap.scaleFactorX100 > 800u) {
    if (err != nullptr) *err = "scaleFactorX100 out of [50, 800]";
    return false;
  }
  if (snap.accentRgba == 0u) {
    if (err != nullptr) *err = "accentRgba is zero";
    return false;
  }
  return true;
}

inline bool validate_locale_snapshot(
    const nv::hybrid::LocaleSnapshot& loc, std::string* err = nullptr) {
  if (loc.tag.empty() || loc.language.empty() || loc.timezone.empty()) {
    if (err != nullptr) *err = "locale tag, language, or timezone is empty";
    return false;
  }
  if (!nv::hybrid::is_valid_TextDirection(
          static_cast<NvHybridTextDirection>(loc.textDirection))) {
    if (err != nullptr) *err = "invalid TextDirection discriminant";
    return false;
  }
  if (loc.tag.find('_') != std::string::npos) {
    if (err != nullptr) *err = "locale tag was not normalized to BCP-47 hyphen separator";
    return false;
  }
  if (!loc.tag.starts_with(loc.language)) {
    if (err != nullptr) *err = "locale tag does not begin with language subtag";
    return false;
  }
  return true;
}

struct DecodedEvent {
  uint32_t event_id = 0u;
  std::optional<nv::hybrid::RawThemeSnapshot> theme;
  std::optional<nv::hybrid::LocaleSnapshot> locale;
  std::string summary;
};

inline DecodedEvent decode_wire_event(uint32_t event_id, const uint8_t* ptr, size_t len) {
  DecodedEvent out{};
  out.event_id = event_id;
  nv::host::WireReader reader(std::span<const uint8_t>(ptr, len));
  switch (event_id) {
    case NV_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED: {
      const auto ev = nv::hybrid::SystemEnvThemeChangedEvent::decode_wire(reader);
      if (!reader.require_end()) {
        throw std::runtime_error("malformed or trailing bytes in themeChanged");
      }
      out.theme = ev.snapshot;
      out.summary = "themeChanged(" + format_theme_summary(ev.snapshot) + ")";
      break;
    }
    case NV_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED: {
      const auto ev = nv::hybrid::SystemEnvLocaleChangedEvent::decode_wire(reader);
      if (!reader.require_end()) {
        throw std::runtime_error("malformed or trailing bytes in localeChanged");
      }
      out.locale = ev.locale;
      out.summary = "localeChanged(" + format_locale_summary(ev.locale) + ")";
      break;
    }
    default:
      out.summary = "unknownEvent(id=" + std::to_string(event_id) + ")";
      break;
  }
  return out;
}

}  // namespace nv::system_env::showcase
