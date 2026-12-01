#import "NveSystemEnvApple.h"
#include "nve_system_env_apple_core.h"

#import <Foundation/Foundation.h>
#include <nve/system_env/locale_parser.hpp>

#include <cmath>
#include <mutex>
#include <string>

namespace nve::system_env::apple {

namespace {

nve::hybrid::RawThemeSnapshot sample_theme_live(
    const std::optional<uint16_t>& scale_override) {
  NveSystemEnvAppleTheme raw{};
  nve_system_env_apple_get_theme(&raw);
  const uint16_t scale = scale_override.has_value() ? *scale_override : raw.scale_factor_x100;
  return nve::system_env_cxx::make_raw_theme_snapshot(
      raw.color_scheme,
      raw.contrast,
      raw.reduced_motion,
      raw.reduced_transparency,
      raw.accent_rgba,
      raw.font_scale_x1000,
      scale);
}

nve::hybrid::LocaleSnapshot sample_locale_live() {
  nve::hybrid::LocaleSnapshot out{};
  nve_system_env_apple_get_locale(
      [](void* ctx,
         const uint8_t* tag,
         size_t tag_len,
         const uint8_t* lang,
         size_t lang_len,
         const uint8_t* region,
         size_t region_len,
         uint8_t is_rtl,
         uint8_t uses_24h,
         const uint8_t* tz,
         size_t tz_len) {
        auto* dst = static_cast<nve::hybrid::LocaleSnapshot*>(ctx);
        dst->tag.assign(reinterpret_cast<const char*>(tag), tag_len);
        dst->language.assign(reinterpret_cast<const char*>(lang), lang_len);
        dst->region.assign(reinterpret_cast<const char*>(region), region_len);
        dst->textDirection =
            is_rtl != 0u ? nve::hybrid::TextDirection::Rtl : nve::hybrid::TextDirection::Ltr;
        dst->uses24hClock = uses_24h != 0u;
        dst->timezone.assign(reinterpret_cast<const char*>(tz), tz_len);
      },
      &out);
  return out;
}

}  // namespace

struct AppleSystemEnvHost::State {
  std::mutex mu;
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  std::optional<uint16_t> scale_factor_override;
  std::optional<nve::hybrid::RawThemeSnapshot> cached_theme;
  NveSystemEnvAppleObserver* observer = nullptr;

  static void on_core_theme_changed(void* ctx) {
    auto* st = static_cast<State*>(ctx);
    if (st == nullptr) return;
    std::optional<uint16_t> scale_override;
    NveDirectEventSink cur{nullptr, nullptr};
    NveSurfaceToken target{0u, 0u};
    {
      std::lock_guard<std::mutex> lock(st->mu);
      scale_override = st->scale_factor_override;
      cur = st->sink;
      target = st->target;
    }
    const auto snap = sample_theme_live(scale_override);
    {
      std::lock_guard<std::mutex> lock(st->mu);
      st->cached_theme = snap;
    }
    if (cur.emit_fn != nullptr) {
      (void)nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(cur, target, snap);
    }
  }

  static void on_core_locale_changed(void* ctx) {
    auto* st = static_cast<State*>(ctx);
    if (st == nullptr) return;
    NveDirectEventSink cur{nullptr, nullptr};
    NveSurfaceToken target{0u, 0u};
    {
      std::lock_guard<std::mutex> lock(st->mu);
      cur = st->sink;
      target = st->target;
    }
    if (cur.emit_fn != nullptr) {
      (void)nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(
          cur, target, sample_locale_live());
    }
  }
};

AppleSystemEnvHost::AppleSystemEnvHost() : state_(std::make_shared<State>()) {}

AppleSystemEnvHost::~AppleSystemEnvHost() {
  stopObserving();
  NveSystemEnvAppleObserver* obs = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    obs = state_->observer;
    state_->observer = nullptr;
  }
  nve_system_env_apple_observer_destroy(obs);
}

nve::hybrid::RawThemeSnapshot AppleSystemEnvHost::getTheme(NveSurfaceToken /*surface*/) {
  std::optional<uint16_t> scale_override;
  if (![NSThread isMainThread]) {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->cached_theme.has_value()) return *state_->cached_theme;
    scale_override = state_->scale_factor_override;
  } else {
    std::lock_guard<std::mutex> lock(state_->mu);
    scale_override = state_->scale_factor_override;
  }
  const auto snap = sample_theme_live(scale_override);
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->cached_theme = snap;
  }
  return snap;
}

nve::hybrid::LocaleSnapshot AppleSystemEnvHost::getLocale(NveSurfaceToken /*surface*/) {
  return sample_locale_live();
}

void AppleSystemEnvHost::startObserving(NveDirectEventSink sink) {
  start_watching(sink, NveSurfaceToken{0u, 0u}, true);
}

void AppleSystemEnvHost::start_watching(
    NveDirectEventSink sink, NveSurfaceToken target, bool emit_initial) {
  NveSystemEnvAppleObserver* obs = nullptr;
  std::optional<uint16_t> scale_override;
  const NveSurfaceToken canonical_target = nve::host::canonicalize_surface_token(target);
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = sink;
    state_->target = canonical_target;
    scale_override = state_->scale_factor_override;
    if (state_->observer == nullptr) {
      state_->observer = nve_system_env_apple_observer_create(
          &State::on_core_theme_changed, &State::on_core_locale_changed, state_.get());
    }
    obs = state_->observer;
  }
  nve_system_env_apple_observer_start(obs);
  if (emit_initial && sink.emit_fn != nullptr) {
    const auto snap = sample_theme_live(scale_override);
    {
      std::lock_guard<std::mutex> lock(state_->mu);
      state_->cached_theme = snap;
    }
    (void)nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(sink, canonical_target, snap);
    (void)nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(
        sink, canonical_target, sample_locale_live());
  } else if ([NSThread isMainThread]) {
    const auto snap = sample_theme_live(scale_override);
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->cached_theme = snap;
  }
}

void AppleSystemEnvHost::stopObserving() noexcept {
  NveSystemEnvAppleObserver* obs = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = NveDirectEventSink{nullptr, nullptr};
    obs = state_->observer;
  }
  nve_system_env_apple_observer_stop(obs);
}

void AppleSystemEnvHost::set_scale_factor(double scale_factor) {
  if (!std::isfinite(scale_factor) || scale_factor <= 0.0) return;
  const uint16_t clamped = nve::system_env_cxx::clamp_scale_factor_x100(scale_factor);
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->scale_factor_override = clamped;
    target = state_->target;
  }
  (void)notifyThemeChanged(std::nullopt, target);
}

int32_t AppleSystemEnvHost::notifyThemeChanged(
    std::optional<nve::hybrid::RawThemeSnapshot> override_snapshot, NveSurfaceToken target) {
  NveDirectEventSink cur{nullptr, nullptr};
  std::optional<uint16_t> scale_override;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    cur = state_->sink;
    scale_override = state_->scale_factor_override;
  }
  if (cur.emit_fn == nullptr) return NVE_MOD_UNSUPPORTED;
  const auto snap =
      override_snapshot.has_value() ? *override_snapshot : sample_theme_live(scale_override);
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->cached_theme = snap;
  }
  return nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(cur, target, snap);
}

int32_t AppleSystemEnvHost::notifyLocaleChanged(
    std::optional<nve::hybrid::LocaleSnapshot> override_locale, NveSurfaceToken target) {
  NveDirectEventSink cur{nullptr, nullptr};
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    cur = state_->sink;
  }
  if (cur.emit_fn == nullptr) return NVE_MOD_UNSUPPORTED;
  const auto loc = override_locale.has_value() ? *override_locale : sample_locale_live();
  return nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(cur, target, loc);
}

}  // namespace nve::system_env::apple
