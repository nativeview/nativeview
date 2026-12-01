#pragma once

#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <memory>
#include <optional>

namespace nve::system_env::apple {

/// Apple (macOS AppKit/Foundation & iOS UIKit/Foundation) Direct-FFI SystemEnv host leaf backed by
/// canonical `NveSystemEnvAppleCore` (`nve_system_env_apple_core.{h,m}`).
class AppleSystemEnvHost final : public nve::hybrid::HybridSystemEnvHost {
 public:
  AppleSystemEnvHost();
  ~AppleSystemEnvHost() override;

  AppleSystemEnvHost(const AppleSystemEnvHost&) = delete;
  AppleSystemEnvHost& operator=(const AppleSystemEnvHost&) = delete;

  nve::hybrid::RawThemeSnapshot getTheme(NveSurfaceToken surface) override;
  nve::hybrid::LocaleSnapshot getLocale(NveSurfaceToken surface) override;

  /// Installs OS appearance / accessibility / locale observers and pushes initial retained snapshots.
  void startObserving(NveDirectEventSink sink);

  /// Uniform cross-host alias (`gtk-shell`, `qt-shell`, `libnve_os_modules`).
  void start_watching(
      NveDirectEventSink sink,
      NveSurfaceToken target = NveSurfaceToken{0u, 0u},
      bool emit_initial = true);

  /// Removes all OS observers and detaches the event sink cleanly.
  void stopObserving() noexcept;
  void stop_watching() noexcept { stopObserving(); }

  /// Updates an explicit display scale factor override (used by GTK4 window scale notifications)
  /// and pushes a retained `theme_changed` snapshot.
  void set_scale_factor(double scale_factor);

  /// Pushes a retained `theme_changed` snapshot (uses live OS query when `override_snapshot` is empty).
  int32_t notifyThemeChanged(
      std::optional<nve::hybrid::RawThemeSnapshot> override_snapshot = std::nullopt,
      NveSurfaceToken target = NveSurfaceToken{0u, 0u});

  /// Pushes a retained `locale_changed` snapshot (uses live OS query when `override_locale` is empty).
  int32_t notifyLocaleChanged(
      std::optional<nve::hybrid::LocaleSnapshot> override_locale = std::nullopt,
      NveSurfaceToken target = NveSurfaceToken{0u, 0u});

 private:
  struct State;
  std::shared_ptr<State> state_;
};

}  // namespace nve::system_env::apple
