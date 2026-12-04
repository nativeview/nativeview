#include "NvSystemEnvLinux.hpp"
#include "nv_system_env_linux_core.h"

#include <nv/system_env/locale_parser.hpp>

#include <cmath>
#include <mutex>
#include <optional>
#include <string_view>

namespace nv::system_env_linux {

struct LinuxSystemEnvHost::State {
  mutable std::mutex mu;
  NvDirectEventSink event_sink{nullptr, nullptr};
  NvSurfaceToken event_target{0u, 0u};
  double scale_factor = 1.0;
  std::optional<nv::hybrid::RawThemeSnapshot> last_theme;
  std::optional<nv::hybrid::LocaleSnapshot> last_locale;
  NvSystemEnvLinuxPortalWatcher* watcher = nullptr;
};

namespace {

nv::hybrid::RawThemeSnapshot sample_linux_theme(LinuxSystemEnvHost::State& st) {
  double scale = 1.0;
  NvSystemEnvLinuxPortalWatcher* watcher = nullptr;
  {
    std::lock_guard<std::mutex> lock(st.mu);
    scale = st.scale_factor;
    watcher = st.watcher;
  }
  NvSystemEnvLinuxTheme raw{};
  nv_system_env_linux_get_theme(scale, &raw);
  if (watcher != nullptr) {
    NvSystemEnvLinuxPortalState portal{};
    nv_system_env_linux_portal_watcher_snapshot(watcher, &portal);
    if (portal.has_color_scheme) raw.color_scheme = portal.color_scheme;
    if (portal.has_contrast) raw.contrast = portal.contrast;
    if (portal.has_accent) raw.accent_rgba = portal.accent_rgba;
  }
  return nv::system_env_cxx::make_raw_theme_snapshot(
      raw.color_scheme,
      raw.contrast,
      raw.reduced_motion,
      raw.reduced_transparency,
      raw.accent_rgba,
      raw.font_scale_x1000,
      raw.scale_factor_x100);
}

nv::hybrid::LocaleSnapshot sample_linux_locale() {
  nv::hybrid::LocaleSnapshot out{};
  nv_system_env_linux_get_locale(&nv::system_env_cxx::locale_snapshot_from_raw_cb, &out);
  return out;
}

void on_portal_change(void* ctx) {
  auto* st = static_cast<LinuxSystemEnvHost::State*>(ctx);
  if (st == nullptr) return;
  const auto snap = sample_linux_theme(*st);
  (void)nv::system_env_cxx::push_theme_if_changed(
      st->mu, st->last_theme, st->event_sink, st->event_target, snap, false);
}

}  // namespace

LinuxSystemEnvHost::LinuxSystemEnvHost() : state_(std::make_shared<State>()) {}

LinuxSystemEnvHost::~LinuxSystemEnvHost() {
  stop_watching();
  NvSystemEnvLinuxPortalWatcher* w = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    w = state_->watcher;
    state_->watcher = nullptr;
  }
  nv_system_env_linux_portal_watcher_destroy(w);
}

void LinuxSystemEnvHost::start_watching(
    NvDirectEventSink sink, NvSurfaceToken target, bool emit_initial) {
  NvSystemEnvLinuxPortalWatcher* w = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->event_sink = sink;
    state_->event_target = nv::host::canonicalize_surface_token(target);
    if (state_->watcher == nullptr) {
      state_->watcher = nv_system_env_linux_portal_watcher_create(&on_portal_change, state_.get());
    }
    w = state_->watcher;
  }
  nv_system_env_linux_portal_watcher_start(w);
  if (emit_initial) {
    notify_theme_changed(true);
    notify_locale_changed(true);
  }
}

void LinuxSystemEnvHost::stop_watching() noexcept {
  NvSystemEnvLinuxPortalWatcher* w = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->event_sink = NvDirectEventSink{nullptr, nullptr};
    w = state_->watcher;
  }
  nv_system_env_linux_portal_watcher_stop(w);
}

void LinuxSystemEnvHost::set_scale_factor(double scale_factor) {
  if (!std::isfinite(scale_factor) || scale_factor <= 0.0) return;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->scale_factor = scale_factor;
  }
  notify_theme_changed(false);
}

nv::hybrid::RawThemeSnapshot LinuxSystemEnvHost::getTheme(NvSurfaceToken /*surface*/) {
  return sample_linux_theme(*state_);
}

nv::hybrid::LocaleSnapshot LinuxSystemEnvHost::getLocale(NvSurfaceToken /*surface*/) {
  return sample_linux_locale();
}

void LinuxSystemEnvHost::notify_theme_changed(bool force) {
  const auto snap = sample_linux_theme(*state_);
  (void)nv::system_env_cxx::push_theme_if_changed(
      state_->mu, state_->last_theme, state_->event_sink, state_->event_target, snap, force);
}

void LinuxSystemEnvHost::notify_locale_changed(bool force) {
  const auto loc = sample_linux_locale();
  (void)nv::system_env_cxx::push_locale_if_changed(
      state_->mu, state_->last_locale, state_->event_sink, state_->event_target, loc, force);
}

}  // namespace nv::system_env_linux
