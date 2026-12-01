#include "NveSystemEnvLinux.hpp"
#include "nve_system_env_linux_core.h"

#include <nve/system_env/locale_parser.hpp>

#include <cmath>
#include <mutex>
#include <optional>
#include <string_view>

namespace nve::system_env_linux {

struct LinuxSystemEnvHost::State {
  mutable std::mutex mu;
  NveDirectEventSink event_sink{nullptr, nullptr};
  NveSurfaceToken event_target{0u, 0u};
  double scale_factor = 1.0;
  std::optional<nve::hybrid::RawThemeSnapshot> last_theme;
  std::optional<nve::hybrid::LocaleSnapshot> last_locale;
  NveSystemEnvLinuxPortalWatcher* watcher = nullptr;
};

namespace {

nve::hybrid::RawThemeSnapshot sample_linux_theme(LinuxSystemEnvHost::State& st) {
  double scale = 1.0;
  NveSystemEnvLinuxPortalWatcher* watcher = nullptr;
  {
    std::lock_guard<std::mutex> lock(st.mu);
    scale = st.scale_factor;
    watcher = st.watcher;
  }
  NveSystemEnvLinuxTheme raw{};
  nve_system_env_linux_get_theme(scale, &raw);
  if (watcher != nullptr) {
    NveSystemEnvLinuxPortalState portal{};
    nve_system_env_linux_portal_watcher_snapshot(watcher, &portal);
    if (portal.has_color_scheme) raw.color_scheme = portal.color_scheme;
    if (portal.has_contrast) raw.contrast = portal.contrast;
    if (portal.has_accent) raw.accent_rgba = portal.accent_rgba;
  }
  return nve::system_env_cxx::make_raw_theme_snapshot(
      raw.color_scheme,
      raw.contrast,
      raw.reduced_motion,
      raw.reduced_transparency,
      raw.accent_rgba,
      raw.font_scale_x1000,
      raw.scale_factor_x100);
}

nve::hybrid::LocaleSnapshot sample_linux_locale() {
  nve::hybrid::LocaleSnapshot out{};
  nve_system_env_linux_get_locale(&nve::system_env_cxx::locale_snapshot_from_raw_cb, &out);
  return out;
}

void on_portal_change(void* ctx) {
  auto* st = static_cast<LinuxSystemEnvHost::State*>(ctx);
  if (st == nullptr) return;
  const auto snap = sample_linux_theme(*st);
  (void)nve::system_env_cxx::push_theme_if_changed(
      st->mu, st->last_theme, st->event_sink, st->event_target, snap, false);
}

}  // namespace

LinuxSystemEnvHost::LinuxSystemEnvHost() : state_(std::make_shared<State>()) {}

LinuxSystemEnvHost::~LinuxSystemEnvHost() {
  stop_watching();
  NveSystemEnvLinuxPortalWatcher* w = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    w = state_->watcher;
    state_->watcher = nullptr;
  }
  nve_system_env_linux_portal_watcher_destroy(w);
}

void LinuxSystemEnvHost::start_watching(
    NveDirectEventSink sink, NveSurfaceToken target, bool emit_initial) {
  NveSystemEnvLinuxPortalWatcher* w = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->event_sink = sink;
    state_->event_target = nve::host::canonicalize_surface_token(target);
    if (state_->watcher == nullptr) {
      state_->watcher = nve_system_env_linux_portal_watcher_create(&on_portal_change, state_.get());
    }
    w = state_->watcher;
  }
  nve_system_env_linux_portal_watcher_start(w);
  if (emit_initial) {
    notify_theme_changed(true);
    notify_locale_changed(true);
  }
}

void LinuxSystemEnvHost::stop_watching() noexcept {
  NveSystemEnvLinuxPortalWatcher* w = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->event_sink = NveDirectEventSink{nullptr, nullptr};
    w = state_->watcher;
  }
  nve_system_env_linux_portal_watcher_stop(w);
}

void LinuxSystemEnvHost::set_scale_factor(double scale_factor) {
  if (!std::isfinite(scale_factor) || scale_factor <= 0.0) return;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->scale_factor = scale_factor;
  }
  notify_theme_changed(false);
}

nve::hybrid::RawThemeSnapshot LinuxSystemEnvHost::getTheme(NveSurfaceToken /*surface*/) {
  return sample_linux_theme(*state_);
}

nve::hybrid::LocaleSnapshot LinuxSystemEnvHost::getLocale(NveSurfaceToken /*surface*/) {
  return sample_linux_locale();
}

void LinuxSystemEnvHost::notify_theme_changed(bool force) {
  const auto snap = sample_linux_theme(*state_);
  (void)nve::system_env_cxx::push_theme_if_changed(
      state_->mu, state_->last_theme, state_->event_sink, state_->event_target, snap, force);
}

void LinuxSystemEnvHost::notify_locale_changed(bool force) {
  const auto loc = sample_linux_locale();
  (void)nve::system_env_cxx::push_locale_if_changed(
      state_->mu, state_->last_locale, state_->event_sink, state_->event_target, loc, force);
}

}  // namespace nve::system_env_linux
