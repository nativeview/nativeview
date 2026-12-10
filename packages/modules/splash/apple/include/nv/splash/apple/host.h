#pragma once

#include <nv/splash/SplashHybridSpec.generated.hpp>

namespace nv::splash::apple {

/// Shared Apple Direct-FFI `splash` host leaf delegating to `nv_splash_apple_core`.
class AppleSplashHost final : public nv::hybrid::HybridSplashHost {
 public:
  AppleSplashHost() = default;
  ~AppleSplashHost() override = default;

  void preventAutoHide(NvSurfaceToken surface) override;
  void hide(NvSurfaceToken surface, const nv::hybrid::SplashExit& exit) override;
  nv::hybrid::SplashState state(NvSurfaceToken surface) override;
  nv::hybrid::SplashMetrics metrics(NvSurfaceToken surface) override;
};

}  // namespace nv::splash::apple
