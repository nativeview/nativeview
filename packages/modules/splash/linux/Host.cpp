#include <nv/splash/linux/host.hpp>

#include <nv/splash/validation.h>
#include "nv/splash/linux/core.h"

namespace nv::splash_linux {

void LinuxSplashHost::preventAutoHide(NvSurfaceToken /*surface*/) {
  (void)nv_splash_linux_is_supported();
}

void LinuxSplashHost::hide(NvSurfaceToken /*surface*/, const nv::hybrid::SplashExit& exit) {
  if (!nv_splash_is_valid_exit(static_cast<uint8_t>(exit.kind), exit.durationMs, exit.scaleX1000)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid splash exit parameters");
  }
}

nv::hybrid::SplashState LinuxSplashHost::state(NvSurfaceToken /*surface*/) {
  return nv::hybrid::SplashState::Hidden;
}

nv::hybrid::SplashMetrics LinuxSplashHost::metrics(NvSurfaceToken /*surface*/) {
  return nv::hybrid::SplashMetrics{};
}

}  // namespace nv::splash_linux
