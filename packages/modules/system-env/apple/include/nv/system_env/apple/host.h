#pragma once

#include <nv/system_env/SystemEnvHybridSpec.generated.hpp>

#include <TargetConditionals.h>

#include <cstdint>
#include <memory>
#include <optional>

namespace nv::system_env::apple {

#if TARGET_OS_OSX
/// The user's macOS text size (`font_scale_x1000` of the theme) alone, for a host that needs it
/// before there is an `NSApp`.
uint16_t text_scale_x1000() noexcept;
#endif

/// Apple (macOS AppKit/Foundation & iOS UIKit/Foundation) Direct-FFI SystemEnv host leaf backed by
/// canonical `NativeViewSystemEnvAppleCore` (`nv_system_env_apple_core.{h,m}`).
class AppleSystemEnvHost final : public nv::hybrid::SystemEnvProvider {
 public:
  AppleSystemEnvHost();
  ~AppleSystemEnvHost() override;

  AppleSystemEnvHost(const AppleSystemEnvHost&) = delete;
  AppleSystemEnvHost& operator=(const AppleSystemEnvHost&) = delete;

  nv::hybrid::RawThemeSnapshot getTheme(NvSurfaceToken surface) override;
  nv::hybrid::LocaleSnapshot getLocale(NvSurfaceToken surface) override;

  /// Installs OS appearance / accessibility / locale observers and pushes initial retained snapshots.
  void startObserving(NvDirectEventSink sink);

  /// Uniform cross-host alias (`gtk-shell`, `qt-shell`, `libnv_os_modules`).
  void start_watching(
      NvDirectEventSink sink,
      NvSurfaceToken target = NvSurfaceToken{0u, 0u},
      bool emit_initial = true);

  /// Removes all OS observers and detaches the event sink cleanly.
  void stopObserving() noexcept;
  void stop_watching() noexcept { stopObserving(); }

  /// Updates an explicit display scale factor override (used by GTK4 window scale notifications)
  /// and pushes a retained `theme_changed` snapshot.
  void set_scale_factor(double scale_factor);

  /// Pushes a retained `theme_changed` snapshot (uses live OS query when `override_snapshot` is empty).
  int32_t notifyThemeChanged(
      std::optional<nv::hybrid::RawThemeSnapshot> override_snapshot = std::nullopt,
      NvSurfaceToken target = NvSurfaceToken{0u, 0u});

  /// Pushes a retained `locale_changed` snapshot (uses live OS query when `override_locale` is empty).
  int32_t notifyLocaleChanged(
      std::optional<nv::hybrid::LocaleSnapshot> override_locale = std::nullopt,
      NvSurfaceToken target = NvSurfaceToken{0u, 0u});

 private:
  struct State;
  std::shared_ptr<State> state_;
};

}  // namespace nv::system_env::apple
