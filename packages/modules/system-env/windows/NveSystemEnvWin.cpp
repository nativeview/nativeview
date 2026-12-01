#include "NveSystemEnvWin.hpp"
#include "nve_system_env_win_core.h"

#include <nve/host/ascii.hpp>
#include <nve/system_env/locale_parser.hpp>

#include <string>

namespace nve::system_env_win {

uint16_t dpi_to_scale_factor_x100(uint32_t dpi) noexcept {
  return nve_system_env_win_dpi_to_scale_x100(dpi);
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

nve::hybrid::RawThemeSnapshot WinSystemEnvHost::sample_theme() const {
  NveSystemEnvWinTheme raw{};
  nve_system_env_win_get_theme(
      owner_hwnd_.load(std::memory_order_acquire),
      observed_dpi_.load(std::memory_order_acquire),
      &raw);
  return nve::system_env_cxx::make_raw_theme_snapshot(
      raw.color_scheme,
      raw.contrast,
      raw.reduced_motion,
      raw.reduced_transparency,
      raw.accent_rgba,
      raw.font_scale_x1000,
      raw.scale_factor_x100);
}

nve::hybrid::LocaleSnapshot WinSystemEnvHost::sample_locale() const {
  nve::hybrid::LocaleSnapshot out{};
  nve_system_env_win_get_locale(&nve::system_env_cxx::locale_snapshot_from_raw_cb, &out);
  return out;
}

nve::hybrid::RawThemeSnapshot WinSystemEnvHost::getTheme(NveSurfaceToken /*surface*/) {
  return sample_theme();
}

nve::hybrid::LocaleSnapshot WinSystemEnvHost::getLocale(NveSurfaceToken /*surface*/) {
  return sample_locale();
}

void WinSystemEnvHost::notify_theme_changed(bool force) {
  (void)nve::system_env_cxx::push_theme_if_changed(
      mu_, last_theme_, event_sink_, event_target_, sample_theme(), force);
}

void WinSystemEnvHost::notify_locale_changed(bool force) {
  (void)nve::system_env_cxx::push_locale_if_changed(
      mu_, last_locale_, event_sink_, event_target_, sample_locale(), force);
}

}  // namespace nve::system_env_win
