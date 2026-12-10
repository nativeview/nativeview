// Windows Direct-FFI `splash` host leaf delegating to `nv_splash_win_core`.
#pragma once

#include <nv/splash/SplashHybridSpec.generated.hpp>

namespace nv::splash_win {

/// Windows `HybridSplashHost` delegating to `core.c`.
class WinSplashHost final : public nv::hybrid::HybridSplashHost {
 public:
  WinSplashHost() = default;
  ~WinSplashHost() override = default;

  void preventAutoHide(NvSurfaceToken surface) override;
  void hide(NvSurfaceToken surface, const nv::hybrid::SplashExit& exit) override;
  nv::hybrid::SplashState state(NvSurfaceToken surface) override;
  nv::hybrid::SplashMetrics metrics(NvSurfaceToken surface) override;
};

}  // namespace nv::splash_win
