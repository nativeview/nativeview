#pragma once

#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <memory>
#include <optional>

namespace nve::system_env::apple {

/// Apple (macOS AppKit/Foundation & iOS UIKit/Foundation) Direct-FFI SystemEnv host leaf with
/// live KVO/notification observers pushing retained `theme_changed` / `locale_changed` snapshots.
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

  /// Removes all OS observers and detaches the event sink cleanly.
  void stopObserving();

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
