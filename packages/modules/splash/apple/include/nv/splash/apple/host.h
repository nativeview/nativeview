#pragma once

#include <nv/splash/SplashHybridSpec.generated.hpp>

#include <atomic>

struct NvSplashAppleHandle;

namespace nv::splash::apple {

/// Attaches the process-wide Apple splash overlay to a `UIWindow *` (iOS) or `NSWindow *` (macOS).
void attach_window(void* native_window) noexcept;

/// Signals that the Apple host rendered its first frame; dismisses unless held/prevented.
void notify_first_frame() noexcept;

/// Unconditionally dismisses the Apple splash overlay (e.g. on fatal host load errors).
void force_hide() noexcept;

/// Shared Apple Direct-FFI `splash` host leaf delegating to `NativeViewSplashAppleCore`.
class AppleSplashHost final : public nv::hybrid::HybridSplashHost {
 public:
  AppleSplashHost() noexcept;
  explicit AppleSplashHost(NvSplashAppleHandle* handle, bool owns_handle = false) noexcept;
  ~AppleSplashHost() override;

  AppleSplashHost(const AppleSplashHost&) = delete;
  AppleSplashHost& operator=(const AppleSplashHost&) = delete;

  void preventAutoHide(NvSurfaceToken surface) override;
  void hide(NvSurfaceToken surface, const nv::hybrid::SplashExit& exit) override;
  nv::hybrid::SplashState state(NvSurfaceToken surface) override;
  nv::hybrid::SplashMetrics metrics(NvSurfaceToken surface) override;

  void attachWindow(void* native_window) noexcept;
  void notifyFirstFrame() noexcept;

 private:
  NvSplashAppleHandle* ensureHandle() noexcept;

  std::atomic<NvSplashAppleHandle*> handle_{nullptr};
  bool owns_handle_ = false;
};

}  // namespace nv::splash::apple
