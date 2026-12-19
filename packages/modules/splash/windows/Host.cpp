#include <nv/splash/windows/host.hpp>

#include <nv/splash/validation.h>

namespace nv::splash::windows {

static_assert(NV_SPLASH_OK == NV_MOD_OK, "Windows splash OK mismatch");
static_assert(NV_SPLASH_UNSUPPORTED == NV_MOD_UNSUPPORTED, "Windows splash UNSUPPORTED mismatch");
static_assert(NV_SPLASH_INVALID_ARG == NV_MOD_INVALID_ARG, "Windows splash INVALID_ARG mismatch");
static_assert(NV_SPLASH_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Windows splash INTERNAL_ERROR mismatch");
static_assert(NV_SPLASH_STATE_VISIBLE == NV_HYBRID_SPLASH_STATE_VISIBLE,
              "Windows splash Visible state mismatch");
static_assert(NV_SPLASH_STATE_HIDING == NV_HYBRID_SPLASH_STATE_HIDING,
              "Windows splash Hiding state mismatch");
static_assert(NV_SPLASH_STATE_HIDDEN == NV_HYBRID_SPLASH_STATE_HIDDEN,
              "Windows splash Hidden state mismatch");

WindowsSplashHost::WindowsSplashHost() : raw_(nv_splash_win_create()) {}

WindowsSplashHost::~WindowsSplashHost() {
  if (raw_ != nullptr) {
    nv_splash_win_destroy(raw_);
    raw_ = nullptr;
  }
}

void WindowsSplashHost::preventAutoHide(NvSurfaceToken /*surface*/) {
  if (raw_ == nullptr) {
    throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "Windows splash host uninitialized");
  }
  nv::host::throw_if_status_error(nv_splash_win_prevent_auto_hide(raw_), "Windows splash preventAutoHide failed");
}

void WindowsSplashHost::hide(NvSurfaceToken /*surface*/, const nv::hybrid::SplashExit& exit) {
  if (raw_ == nullptr) {
    throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "Windows splash host uninitialized");
  }
  const int32_t rc = nv_splash_win_hide(
      raw_, static_cast<uint8_t>(exit.kind), exit.durationMs, exit.scaleX1000);
  nv::host::throw_if_status_error(rc, "invalid splash exit parameters");
}

nv::hybrid::SplashState WindowsSplashHost::state(NvSurfaceToken /*surface*/) {
  if (raw_ == nullptr) {
    throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "Windows splash host uninitialized");
  }
  uint8_t raw_state = NV_SPLASH_STATE_HIDDEN;
  nv::host::throw_if_status_error(nv_splash_win_state(raw_, &raw_state), "Windows splash state failed");
  return nv::hybrid::decode_SplashState(raw_state);
}

nv::hybrid::SplashMetrics WindowsSplashHost::metrics(NvSurfaceToken /*surface*/) {
  if (raw_ == nullptr) {
    throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "Windows splash host uninitialized");
  }
  NvSplashMetricsData raw_metrics{};
  nv::host::throw_if_status_error(nv_splash_win_metrics(raw_, &raw_metrics), "Windows splash metrics failed");

  nv::hybrid::SplashMetrics out{};
  out.visible = raw_metrics.visible != 0u;
  out.hasIconRect = raw_metrics.has_icon_rect != 0u;
  out.iconX = raw_metrics.icon_x;
  out.iconY = raw_metrics.icon_y;
  out.iconWidth = raw_metrics.icon_width;
  out.iconHeight = raw_metrics.icon_height;
  out.viewportWidth = raw_metrics.viewport_width;
  out.viewportHeight = raw_metrics.viewport_height;
  return out;
}

namespace {
struct SplashWinAutoRegister {
  SplashWinAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<WindowsSplashHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::SplashProvider>(
        nv::hybrid::SplashClient::kServiceId,
        [shared_host, shared_mu]() -> std::shared_ptr<nv::hybrid::SplashProvider> {
          std::lock_guard<std::mutex> lock(*shared_mu);
          if (!*shared_host) *shared_host = std::make_shared<WindowsSplashHost>();
          return *shared_host;
        });
  }
};
const SplashWinAutoRegister g_splash_win_autoregister{};
}  // namespace

}  // namespace nv::splash::windows

extern "C" void nv_splash_win_autoregister_anchor() noexcept {}
