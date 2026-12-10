#import <nv/splash/apple/host.h>

#include <nv/splash/validation.h>
#include "nv/splash/apple/impl.h"

namespace nv::splash::apple {

void AppleSplashHost::preventAutoHide(NvSurfaceToken /*surface*/) {
  (void)nv_splash_apple_is_supported();
}

void AppleSplashHost::hide(NvSurfaceToken /*surface*/, const nv::hybrid::SplashExit& exit) {
  if (!nv_splash_is_valid_exit(static_cast<uint8_t>(exit.kind), exit.durationMs, exit.scaleX1000)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid splash exit parameters");
  }
}

nv::hybrid::SplashState AppleSplashHost::state(NvSurfaceToken /*surface*/) {
  return nv::hybrid::SplashState::Hidden;
}

nv::hybrid::SplashMetrics AppleSplashHost::metrics(NvSurfaceToken /*surface*/) {
  return nv::hybrid::SplashMetrics{};
}

}  // namespace nv::splash::apple
