// Linux Direct-FFI `splash` host leaf delegating to `nv_splash_linux_core` (zero GTK/Qt dep).
#pragma once

#include <nv/splash/SplashHybridSpec.generated.hpp>

namespace nv::splash_linux {

/// Linux `HybridSplashHost` delegating to `core.c`.
class LinuxSplashHost final : public nv::hybrid::HybridSplashHost {
 public:
  LinuxSplashHost() = default;
  ~LinuxSplashHost() override = default;

  void preventAutoHide(NvSurfaceToken surface) override;
  void hide(NvSurfaceToken surface, const nv::hybrid::SplashExit& exit) override;
  nv::hybrid::SplashState state(NvSurfaceToken surface) override;
  nv::hybrid::SplashMetrics metrics(NvSurfaceToken surface) override;
};

}  // namespace nv::splash_linux
