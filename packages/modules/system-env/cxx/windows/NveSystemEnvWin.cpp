#include "NveSystemEnvWin.hpp"

#include <nve/host/ascii.hpp>
#include <nve/host/utf16.hpp>
#include <nve/system_env/locale_parser.hpp>

#include <cstdlib>
#include <cwchar>
#include <string>

#if defined(_WIN32)
#include <windows.h>
#include <dwmapi.h>
#endif

namespace nve::system_env_win {

namespace {

constexpr uint32_t kDefaultWinAccentRgba = 0x0078D4FFu;

}  // namespace

uint16_t dpi_to_scale_factor_x100(uint32_t dpi) noexcept {
  if (dpi == 0u) return 100u;
  return nve::system_env_cxx::clamp_scale_factor_x100(static_cast<double>(dpi) / 96.0);
}

void WinSystemEnvHost::start_watching(
    NveDirectEventSink sink, NveSurfaceToken target, bool emit_initial) {
  {
    std::lock_guard<std::mutex> lock(mu_);
    event_sink_ = sink;
    event_target_ = nve::host::canonicalize_surface_token(target);
  }
  if (emit_initial) {
    notify_theme_changed(true);
    notify_locale_changed(true);
  }
}

void WinSystemEnvHost::stop_watching() noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  event_sink_ = NveDirectEventSink{nullptr, nullptr};
}

void WinSystemEnvHost::on_setting_change(std::string_view param) {
  if (param.empty() || nve::host::ascii_iequals(param, "intl")) {
    notify_locale_changed(false);
  }
  if (param.empty() || nve::host::ascii_iequals(param, "ImmersiveColorSet") ||
      nve::host::ascii_iequals(param, "WindowsThemeElement") ||
      nve::host::ascii_iequals(param, "HighContrast") ||
      nve::host::ascii_iequals(param, "UserPreferencesMask")) {
    notify_theme_changed(false);
  }
}

void WinSystemEnvHost::on_dpi_changed(uint32_t dpi) {
  if (dpi > 0u) {
    observed_dpi_.store(dpi, std::memory_order_release);
    notify_theme_changed(false);
  }
}

#if defined(_WIN32)

namespace {

std::optional<DWORD> read_hkcu_dword(LPCWSTR subkey, LPCWSTR value_name) noexcept {
  DWORD data = 0u;
  DWORD size = sizeof(data);
  const LONG st = ::RegGetValueW(
      HKEY_CURRENT_USER, subkey, value_name, RRF_RT_REG_DWORD, nullptr, &data, &size);
  if (st == ERROR_SUCCESS) return data;
  return std::nullopt;
}

}  // namespace

nve::hybrid::RawThemeSnapshot WinSystemEnvHost::sample_theme() const {
  nve::hybrid::RawThemeSnapshot snap{};
  snap.colorScheme = nve::hybrid::RawColorScheme::Light;
  snap.contrast = nve::hybrid::RawContrastLevel::Standard;
  snap.reducedMotion = false;
  snap.reducedTransparency = false;
  snap.accentRgba = kDefaultWinAccentRgba;
  snap.fontScaleX1000 = 1000u;

  constexpr LPCWSTR kPersonalizeKey =
      L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
  if (const auto light = read_hkcu_dword(kPersonalizeKey, L"AppsUseLightTheme");
      light.has_value() && *light == 0u) {
    snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
  }
  if (const auto transparency = read_hkcu_dword(kPersonalizeKey, L"EnableTransparency");
      transparency.has_value() && *transparency == 0u) {
    snap.reducedTransparency = true;
  }

  HIGHCONTRASTW hc{};
  hc.cbSize = sizeof(hc);
  if (::SystemParametersInfoW(SPI_GETHIGHCONTRAST, sizeof(hc), &hc, 0u) != FALSE &&
      (hc.dwFlags & HCF_HIGHCONTRASTON) != 0u) {
    snap.contrast = nve::hybrid::RawContrastLevel::High;
  }

  BOOL anim = TRUE;
  if (::SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0u, &anim, 0u) != FALSE && anim == FALSE) {
    snap.reducedMotion = true;
  }

  DWORD dwm_color = 0u;
  BOOL opaque = FALSE;
  if (SUCCEEDED(::DwmGetColorizationColor(&dwm_color, &opaque))) {
    snap.accentRgba = nve::system_env_cxx::argb_to_rgba(dwm_color, true);
  }

  if (const auto text_scale =
          read_hkcu_dword(L"Software\\Microsoft\\Accessibility", L"TextScaleFactor");
      text_scale.has_value() && *text_scale >= 100u && *text_scale <= 225u) {
    snap.fontScaleX1000 =
        nve::system_env_cxx::clamp_font_scale_x1000(static_cast<double>(*text_scale) / 100.0);
  }

  UINT dpi = observed_dpi_.load(std::memory_order_acquire);
  if (HWND hwnd = static_cast<HWND>(owner_hwnd_.load(std::memory_order_acquire)); hwnd != nullptr) {
    const UINT win_dpi = ::GetDpiForWindow(hwnd);
    if (win_dpi > 0u) dpi = win_dpi;
  } else if (dpi == 96u) {
    const UINT sys_dpi = ::GetDpiForSystem();
    if (sys_dpi > 0u) dpi = sys_dpi;
  }
  snap.scaleFactorX100 = dpi_to_scale_factor_x100(dpi);
  return snap;
}

nve::hybrid::LocaleSnapshot WinSystemEnvHost::sample_locale() const {
  wchar_t locale_buf[LOCALE_NAME_MAX_LENGTH]{};
  std::string raw_tag = "en-US";
  const int n = ::GetUserDefaultLocaleName(locale_buf, LOCALE_NAME_MAX_LENGTH);
  if (n > 1) {
    if (const auto u8 = nve::host::utf16_to_utf8(std::u16string_view(
            reinterpret_cast<const char16_t*>(locale_buf), static_cast<size_t>(n - 1)));
        u8.has_value() && !u8->empty()) {
      raw_tag = *u8;
    }
  }

  bool uses_24h = false;
  wchar_t time_fmt[80]{};
  if (::GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, LOCALE_SSHORTTIME, time_fmt, 80) > 0) {
    uses_24h = std::wcschr(time_fmt, L'H') != nullptr;
  }

  std::string tz = "UTC";
  DYNAMIC_TIME_ZONE_INFORMATION dtzi{};
  if (::GetDynamicTimeZoneInformation(&dtzi) != TIME_ZONE_ID_INVALID &&
      dtzi.TimeZoneKeyName[0] != L'\0') {
    const size_t tlen = std::wcslen(dtzi.TimeZoneKeyName);
    if (const auto u8 = nve::host::utf16_to_utf8(
            std::u16string_view(reinterpret_cast<const char16_t*>(dtzi.TimeZoneKeyName), tlen));
        u8.has_value() && !u8->empty()) {
      tz = *u8;
    }
  }

  return nve::system_env_cxx::parse_locale_tag(raw_tag, tz, uses_24h);
}

#else

nve::hybrid::RawThemeSnapshot WinSystemEnvHost::sample_theme() const {
  nve::hybrid::RawThemeSnapshot snap{};
  snap.colorScheme = nve::hybrid::RawColorScheme::Light;
  snap.contrast = nve::hybrid::RawContrastLevel::Standard;
  snap.reducedMotion = false;
  snap.reducedTransparency = false;
  snap.accentRgba = kDefaultWinAccentRgba;
  snap.fontScaleX1000 = 1000u;
  snap.scaleFactorX100 = dpi_to_scale_factor_x100(observed_dpi_.load(std::memory_order_acquire));
  return snap;
}

nve::hybrid::LocaleSnapshot WinSystemEnvHost::sample_locale() const {
  const char* raw = std::getenv("LC_ALL");
  if (raw == nullptr || raw[0] == '\0') raw = std::getenv("LANG");
  const char* tz = std::getenv("TZ");
  return nve::system_env_cxx::parse_locale_tag(
      raw != nullptr ? raw : "en-US", tz != nullptr ? tz : "UTC", false);
}

#endif

nve::hybrid::RawThemeSnapshot WinSystemEnvHost::getTheme(NveSurfaceToken /*surface*/) {
  return sample_theme();
}

nve::hybrid::LocaleSnapshot WinSystemEnvHost::getLocale(NveSurfaceToken /*surface*/) {
  return sample_locale();
}

void WinSystemEnvHost::notify_theme_changed(bool force) {
  const nve::hybrid::RawThemeSnapshot snap = sample_theme();
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (!force && last_theme_.has_value() &&
        nve::system_env_cxx::theme_snapshots_equal(*last_theme_, snap)) {
      return;
    }
    last_theme_ = snap;
    sink = event_sink_;
    target = event_target_;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(sink, target, snap);
  }
}

void WinSystemEnvHost::notify_locale_changed(bool force) {
  const nve::hybrid::LocaleSnapshot loc = sample_locale();
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (!force && last_locale_.has_value() &&
        nve::system_env_cxx::locale_snapshots_equal(*last_locale_, loc)) {
      return;
    }
    last_locale_ = loc;
    sink = event_sink_;
    target = event_target_;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(sink, target, loc);
  }
}

}  // namespace nve::system_env_win
