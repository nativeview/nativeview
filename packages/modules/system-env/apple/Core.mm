#import <nv/system_env/apple/host.h>
#include "nv/system_env/apple/core.h"

#import <Foundation/Foundation.h>
#include <nv/system_env/locale_parser.hpp>

#include <cmath>
#include <mutex>
#include <string>

namespace nv::system_env::apple {

#if TARGET_OS_OSX
uint16_t text_scale_x1000() noexcept { return nv_system_env_apple_text_scale_x1000(); }
#endif

namespace {

nv::hybrid::RawThemeSnapshot sample_theme_live(
    const std::optional<uint16_t>& scale_override) {
  NvSystemEnvAppleTheme raw{};
  nv_system_env_apple_get_theme(&raw);
  const uint16_t scale = scale_override.has_value() ? *scale_override : raw.scale_factor_x100;
  return nv::system_env_cxx::make_raw_theme_snapshot(
      raw.color_scheme,
      raw.contrast,
      raw.reduced_motion,
      raw.reduced_transparency,
      raw.accent_rgba,
      raw.font_scale_x1000,
      scale);
}

nv::hybrid::LocaleSnapshot sample_locale_live() {
  nv::hybrid::LocaleSnapshot out{};
  nv_system_env_apple_get_locale(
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
        auto* dst = static_cast<nv::hybrid::LocaleSnapshot*>(ctx);
        dst->tag.assign(reinterpret_cast<const char*>(tag), tag_len);
        dst->language.assign(reinterpret_cast<const char*>(lang), lang_len);
        dst->region.assign(reinterpret_cast<const char*>(region), region_len);
        dst->textDirection =
            is_rtl != 0u ? nv::hybrid::TextDirection::Rtl : nv::hybrid::TextDirection::Ltr;
        dst->uses24hClock = uses_24h != 0u;
        dst->timezone.assign(reinterpret_cast<const char*>(tz), tz_len);
      },
      &out);
  return out;
}

}  // namespace

struct AppleSystemEnvHost::State {
  std::mutex mu;
  NvDirectEventSink sink{nullptr, nullptr};
  NvSurfaceToken target{0u, 0u};
  std::optional<uint16_t> scale_factor_override;
  std::optional<nv::hybrid::RawThemeSnapshot> cached_theme;
  NvSystemEnvAppleObserver* observer = nullptr;

  static void on_core_theme_changed(void* ctx) {
    auto* st = static_cast<State*>(ctx);
    if (st == nullptr) return;
    std::optional<uint16_t> scale_override;
    NvDirectEventSink cur{nullptr, nullptr};
    NvSurfaceToken target{0u, 0u};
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
      (void)nv::hybrid::SystemEnvHostRegistration::pushThemeChanged(cur, target, snap);
    }
  }

  static void on_core_locale_changed(void* ctx) {
    auto* st = static_cast<State*>(ctx);
    if (st == nullptr) return;
    NvDirectEventSink cur{nullptr, nullptr};
    NvSurfaceToken target{0u, 0u};
    {
      std::lock_guard<std::mutex> lock(st->mu);
      cur = st->sink;
      target = st->target;
    }
    if (cur.emit_fn != nullptr) {
      (void)nv::hybrid::SystemEnvHostRegistration::pushLocaleChanged(
          cur, target, sample_locale_live());
    }
  }
};

AppleSystemEnvHost::AppleSystemEnvHost() : state_(std::make_shared<State>()) {}

AppleSystemEnvHost::~AppleSystemEnvHost() {
  stopObserving();
  NvSystemEnvAppleObserver* obs = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    obs = state_->observer;
    state_->observer = nullptr;
  }
  nv_system_env_apple_observer_destroy(obs);
}

nv::hybrid::RawThemeSnapshot AppleSystemEnvHost::getTheme(NvSurfaceToken /*surface*/) {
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

nv::hybrid::LocaleSnapshot AppleSystemEnvHost::getLocale(NvSurfaceToken /*surface*/) {
  return sample_locale_live();
}

void AppleSystemEnvHost::startObserving(NvDirectEventSink sink) {
  start_watching(sink, NvSurfaceToken{0u, 0u}, true);
}

void AppleSystemEnvHost::start_watching(
    NvDirectEventSink sink, NvSurfaceToken target, bool emit_initial) {
  NvSystemEnvAppleObserver* obs = nullptr;
  std::optional<uint16_t> scale_override;
  const NvSurfaceToken canonical_target = nv::host::canonicalize_surface_token(target);
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = sink;
    state_->target = canonical_target;
    scale_override = state_->scale_factor_override;
    if (state_->observer == nullptr) {
      state_->observer = nv_system_env_apple_observer_create(
          &State::on_core_theme_changed, &State::on_core_locale_changed, state_.get());
    }
    obs = state_->observer;
  }
  nv_system_env_apple_observer_start(obs);
  if (emit_initial && sink.emit_fn != nullptr) {
    const auto snap = sample_theme_live(scale_override);
    {
      std::lock_guard<std::mutex> lock(state_->mu);
      state_->cached_theme = snap;
    }
    (void)nv::hybrid::SystemEnvHostRegistration::pushThemeChanged(sink, canonical_target, snap);
    (void)nv::hybrid::SystemEnvHostRegistration::pushLocaleChanged(
        sink, canonical_target, sample_locale_live());
  } else if ([NSThread isMainThread]) {
    const auto snap = sample_theme_live(scale_override);
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->cached_theme = snap;
  }
}

void AppleSystemEnvHost::stopObserving() noexcept {
  NvSystemEnvAppleObserver* obs = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->sink = NvDirectEventSink{nullptr, nullptr};
    obs = state_->observer;
  }
  nv_system_env_apple_observer_stop(obs);
}

void AppleSystemEnvHost::set_scale_factor(double scale_factor) {
  if (!std::isfinite(scale_factor) || scale_factor <= 0.0) return;
  const uint16_t clamped = nv::system_env_cxx::clamp_scale_factor_x100(scale_factor);
  NvSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->scale_factor_override = clamped;
    target = state_->target;
  }
  (void)notifyThemeChanged(std::nullopt, target);
}

int32_t AppleSystemEnvHost::notifyThemeChanged(
    std::optional<nv::hybrid::RawThemeSnapshot> override_snapshot, NvSurfaceToken target) {
  NvDirectEventSink cur{nullptr, nullptr};
  std::optional<uint16_t> scale_override;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    cur = state_->sink;
    scale_override = state_->scale_factor_override;
  }
  if (cur.emit_fn == nullptr) return NV_MOD_UNSUPPORTED;
  const auto snap =
      override_snapshot.has_value() ? *override_snapshot : sample_theme_live(scale_override);
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->cached_theme = snap;
  }
  return nv::hybrid::SystemEnvHostRegistration::pushThemeChanged(cur, target, snap);
}

int32_t AppleSystemEnvHost::notifyLocaleChanged(
    std::optional<nv::hybrid::LocaleSnapshot> override_locale, NvSurfaceToken target) {
  NvDirectEventSink cur{nullptr, nullptr};
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    cur = state_->sink;
  }
  if (cur.emit_fn == nullptr) return NV_MOD_UNSUPPORTED;
  const auto loc = override_locale.has_value() ? *override_locale : sample_locale_live();
  return nv::hybrid::SystemEnvHostRegistration::pushLocaleChanged(cur, target, loc);
}

namespace {
struct SystemEnvAppleAutoRegister {
  SystemEnvAppleAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<AppleSystemEnvHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    auto ensure_host = [shared_host, shared_mu]() -> std::shared_ptr<AppleSystemEnvHost> {
      std::lock_guard<std::mutex> lock(*shared_mu);
      if (!*shared_host) *shared_host = std::make_shared<AppleSystemEnvHost>();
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
          host->startObserving(hub->direct_event_sink());
          return hub;
        });
  }
};
const SystemEnvAppleAutoRegister g_system_env_apple_autoregister{};
}  // namespace

}  // namespace nv::system_env::apple

extern "C" void nv_system_env_apple_autoregister_anchor() noexcept {}
