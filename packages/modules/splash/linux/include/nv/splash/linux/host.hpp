// Linux Direct-FFI `splash` host leaf delegating to `nv_splash_linux` pure-C11 core (zero GTK/Qt dep).
#pragma once

#include <nv/splash/SplashHybridSpec.generated.hpp>
#include <nv/splash/linux/core.h>

namespace nv::splash::linux_host {

/// Linux `HybridSplashHost` delegating to the canonical pure-C11 `linux/core.c`.
class LinuxSplashHost final : public nv::hybrid::HybridSplashHost {
 public:
  LinuxSplashHost();
  ~LinuxSplashHost() override;

  LinuxSplashHost(const LinuxSplashHost&) = delete;
  LinuxSplashHost& operator=(const LinuxSplashHost&) = delete;

  /// Raw C11 core handle for GTK4 (`gtk/overlay.hpp`) or Qt 6 (`qt/overlay.hpp`) presenters.
  [[nodiscard]] NvSplashLinuxHost* raw() noexcept { return raw_; }
  [[nodiscard]] const NvSplashLinuxHost* raw() const noexcept { return raw_; }

  void preventAutoHide(NvSurfaceToken surface) override;
  void hide(NvSurfaceToken surface, const nv::hybrid::SplashExit& exit) override;
  nv::hybrid::SplashState state(NvSurfaceToken surface) override;
  nv::hybrid::SplashMetrics metrics(NvSurfaceToken surface) override;

 private:
  NvSplashLinuxHost* raw_ = nullptr;
};

}  // namespace nv::splash::linux_host
