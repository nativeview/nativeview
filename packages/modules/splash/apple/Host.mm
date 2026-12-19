#import <nv/splash/apple/host.h>

#include <nv/splash/validation.h>
#include "nv/splash/apple/impl.h"

static_assert(NV_SPLASH_APPLE_OK == NV_MOD_OK, "Apple splash OK mismatch");
static_assert(NV_SPLASH_APPLE_UNSUPPORTED == NV_MOD_UNSUPPORTED, "Apple splash UNSUPPORTED mismatch");
static_assert(NV_SPLASH_APPLE_INVALID_ARG == NV_MOD_INVALID_ARG, "Apple splash INVALID_ARG mismatch");
static_assert(NV_SPLASH_APPLE_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Apple splash INTERNAL_ERROR mismatch");
static_assert(static_cast<uint8_t>(nv::hybrid::SplashState::Visible) == NV_SPLASH_STATE_VISIBLE);
static_assert(static_cast<uint8_t>(nv::hybrid::SplashState::Hiding) == NV_SPLASH_STATE_HIDING);
static_assert(static_cast<uint8_t>(nv::hybrid::SplashState::Hidden) == NV_SPLASH_STATE_HIDDEN);

namespace nv::splash::apple {

void attach_window(void* native_window) noexcept {
  nv_splash_apple_attach_window(native_window);
}

void notify_first_frame() noexcept {
  nv_splash_apple_notify_first_frame();
}

void force_hide() noexcept {
  nv_splash_apple_force_hide();
}

AppleSplashHost::AppleSplashHost() noexcept = default;

AppleSplashHost::AppleSplashHost(NvSplashAppleHandle* handle, bool owns_handle) noexcept
    : handle_(handle), owns_handle_(handle != nullptr && owns_handle) {}

NvSplashAppleHandle* AppleSplashHost::ensureHandle() noexcept {
  if (auto* h = handle_.load(std::memory_order_acquire); h != nullptr) return h;
  auto* shared = nv_splash_apple_shared();
  NvSplashAppleHandle* expected = nullptr;
  if (handle_.compare_exchange_strong(expected, shared, std::memory_order_acq_rel)) {
    return shared;
  }
  return expected;
}

AppleSplashHost::~AppleSplashHost() {
  auto* h = handle_.exchange(nullptr, std::memory_order_acq_rel);
  if (owns_handle_ && h != nullptr) {
    nv_splash_apple_destroy(h);
  }
}

void AppleSplashHost::preventAutoHide(NvSurfaceToken /*surface*/) {
  const int32_t rc = nv_splash_apple_prevent_auto_hide(ensureHandle());
  if (rc < 0) {
    throw nv::host::DirectError(rc, "AppleSplashHost::preventAutoHide failed");
  }
}

void AppleSplashHost::hide(NvSurfaceToken /*surface*/, const nv::hybrid::SplashExit& exit) {
  if (!nv_splash_is_valid_exit(static_cast<uint8_t>(exit.kind), exit.durationMs, exit.scaleX1000)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid splash exit parameters");
  }
  const int32_t rc = nv_splash_apple_hide(
      ensureHandle(), static_cast<uint8_t>(exit.kind), exit.durationMs, exit.scaleX1000);
  if (rc < 0) {
    throw nv::host::DirectError(rc, "AppleSplashHost::hide failed");
  }
}

nv::hybrid::SplashState AppleSplashHost::state(NvSurfaceToken /*surface*/) {
  uint8_t raw = NV_SPLASH_STATE_HIDDEN;
  const int32_t rc = nv_splash_apple_state(ensureHandle(), &raw);
  if (rc < 0) {
    throw nv::host::DirectError(rc, "AppleSplashHost::state failed");
  }
  return nv::hybrid::decode_SplashState(raw);
}

nv::hybrid::SplashMetrics AppleSplashHost::metrics(NvSurfaceToken /*surface*/) {
  NvSplashAppleMetrics raw{};
  const int32_t rc = nv_splash_apple_metrics(ensureHandle(), &raw);
  if (rc < 0) {
    throw nv::host::DirectError(rc, "AppleSplashHost::metrics failed");
  }
  nv::hybrid::SplashMetrics out{};
  out.visible = raw.visible != 0u;
  out.hasIconRect = raw.has_icon_rect != 0u;
  out.iconX = raw.icon_x;
  out.iconY = raw.icon_y;
  out.iconWidth = raw.icon_width;
  out.iconHeight = raw.icon_height;
  out.viewportWidth = raw.viewport_width;
  out.viewportHeight = raw.viewport_height;
  return out;
}

void AppleSplashHost::attachWindow(void* native_window) noexcept {
  nv_splash_apple_attach_window_handle(ensureHandle(), native_window);
}

void AppleSplashHost::notifyFirstFrame() noexcept {
  nv_splash_apple_notify_first_frame_handle(ensureHandle());
}

namespace {
struct SplashAppleAutoRegister {
  SplashAppleAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<AppleSplashHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::SplashProvider>(
        nv::hybrid::SplashClient::kServiceId,
        [shared_host, shared_mu]() -> std::shared_ptr<nv::hybrid::SplashProvider> {
          std::lock_guard<std::mutex> lock(*shared_mu);
          if (!*shared_host) *shared_host = std::make_shared<AppleSplashHost>();
          return *shared_host;
        });
  }
};
const SplashAppleAutoRegister g_splash_apple_autoregister{};
}  // namespace

}  // namespace nv::splash::apple

extern "C" void nv_splash_apple_autoregister_anchor() noexcept {}
