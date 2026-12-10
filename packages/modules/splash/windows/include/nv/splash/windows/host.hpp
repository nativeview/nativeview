// Windows Direct-FFI `splash` host leaf delegating to `nv_splash_win` pure-C11 core.
#pragma once

#include <nv/splash/SplashHybridSpec.generated.hpp>
#include <nv/splash/windows/core.h>

namespace nv::splash::windows {

/// Windows `HybridSplashHost` delegating to the canonical pure-C11 `windows/core.c`.
class WindowsSplashHost final : public nv::hybrid::HybridSplashHost {
 public:
  WindowsSplashHost();
  ~WindowsSplashHost() override;

  WindowsSplashHost(const WindowsSplashHost&) = delete;
  WindowsSplashHost& operator=(const WindowsSplashHost&) = delete;

  /// Raw C11 core handle for Win32/D2D overlay presenters (`windows/overlay.h`).
  [[nodiscard]] NvSplashWinHost* raw() noexcept { return raw_; }
  [[nodiscard]] const NvSplashWinHost* raw() const noexcept { return raw_; }

  void preventAutoHide(NvSurfaceToken surface) override;
  void hide(NvSurfaceToken surface, const nv::hybrid::SplashExit& exit) override;
  nv::hybrid::SplashState state(NvSurfaceToken surface) override;
  nv::hybrid::SplashMetrics metrics(NvSurfaceToken surface) override;

 private:
  NvSplashWinHost* raw_ = nullptr;
};

}  // namespace nv::splash::windows
