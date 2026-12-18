#include <nv/system_env/windows/host.hpp>
#include "core.h"

#include <nv/host/ascii.hpp>
#include <nv/system_env/locale_parser.hpp>

#include <string>

namespace nv::system_env_win {

uint16_t dpi_to_scale_factor_x100(uint32_t dpi) noexcept {
  return nv_system_env_win_dpi_to_scale_x100(dpi);
}

void WinSystemEnvHost::start_watching(
    NvDirectEventSink sink, NvSurfaceToken target, bool emit_initial) {
  {
    std::lock_guard<std::mutex> lock(mu_);
    event_sink_ = sink;
    event_target_ = nv::host::canonicalize_surface_token(target);
  }
  if (emit_initial) {
    notify_theme_changed(true);
    notify_locale_changed(true);
  }
}

void WinSystemEnvHost::stop_watching() noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  event_sink_ = NvDirectEventSink{nullptr, nullptr};
}

void WinSystemEnvHost::on_setting_change(std::string_view param) {
  if (param.empty() || nv::host::ascii_iequals(param, "intl")) {
    notify_locale_changed(false);
  }
  if (param.empty() || nv::host::ascii_iequals(param, "ImmersiveColorSet") ||
      nv::host::ascii_iequals(param, "WindowsThemeElement") ||
      nv::host::ascii_iequals(param, "HighContrast") ||
      nv::host::ascii_iequals(param, "UserPreferencesMask")) {
    notify_theme_changed(false);
  }
}

void WinSystemEnvHost::on_dpi_changed(uint32_t dpi) {
  if (dpi > 0u) {
    observed_dpi_.store(dpi, std::memory_order_release);
    notify_theme_changed(false);
  }
}

nv::hybrid::RawThemeSnapshot WinSystemEnvHost::sample_theme() const {
  NvSystemEnvWinTheme raw{};
  nv_system_env_win_get_theme(
      owner_hwnd_.load(std::memory_order_acquire),
      observed_dpi_.load(std::memory_order_acquire),
      &raw);
  return nv::system_env_cxx::make_raw_theme_snapshot(
      raw.color_scheme,
      raw.contrast,
      raw.reduced_motion,
      raw.reduced_transparency,
      raw.accent_rgba,
      raw.font_scale_x1000,
      raw.scale_factor_x100);
}

nv::hybrid::LocaleSnapshot WinSystemEnvHost::sample_locale() const {
  nv::hybrid::LocaleSnapshot out{};
  nv_system_env_win_get_locale(&nv::system_env_cxx::locale_snapshot_from_raw_cb, &out);
  return out;
}

nv::hybrid::RawThemeSnapshot WinSystemEnvHost::getTheme(NvSurfaceToken /*surface*/) {
  return sample_theme();
}

nv::hybrid::LocaleSnapshot WinSystemEnvHost::getLocale(NvSurfaceToken /*surface*/) {
  return sample_locale();
}

void WinSystemEnvHost::notify_theme_changed(bool force) {
  (void)nv::system_env_cxx::push_theme_if_changed(
      mu_, last_theme_, event_sink_, event_target_, sample_theme(), force);
}

void WinSystemEnvHost::notify_locale_changed(bool force) {
  (void)nv::system_env_cxx::push_locale_if_changed(
      mu_, last_locale_, event_sink_, event_target_, sample_locale(), force);
}

namespace {
struct SystemEnvWinAutoRegister {
  SystemEnvWinAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<WinSystemEnvHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    auto ensure_host = [shared_host, shared_mu]() -> std::shared_ptr<WinSystemEnvHost> {
      std::lock_guard<std::mutex> lock(*shared_mu);
      if (!*shared_host) *shared_host = std::make_shared<WinSystemEnvHost>();
      return *shared_host;
    };
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::SystemEnvProvider>(
        nv::hybrid::SystemEnvClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::hybrid::SystemEnvProvider> {
          return ensure_host();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::SystemEnvClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto host = ensure_host();
          auto hub = std::make_shared<nv::host::LocalEventHub>();
          host->start_watching(hub->direct_event_sink());
          return hub;
        });
  }
};
const SystemEnvWinAutoRegister g_system_env_win_autoregister{};
}  // namespace

}  // namespace nv::system_env_win

extern "C" void nv_system_env_win_autoregister_anchor() noexcept {}
