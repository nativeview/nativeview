// Qt 6 Direct-FFI SystemEnv host leaf (`QStyleHints` + `QPalette::Accent` + `QLocale` + live signals).
#pragma once

#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <memory>
#include <mutex>
#include <optional>

namespace nve::system_env_qt {

/// Qt 6 `HybridSystemEnvHost` backed by `QStyleHints::colorScheme()`, `QPalette::accent()`,
/// `QLocale::system()`, and `QTimeZone::systemTimeZoneId()`, forwarding `colorSchemeChanged`,
/// `contrastPreferenceChanged`, `ApplicationPaletteChange`, and `LocaleChange` into retained
/// `DirectEventHub` snapshots.
class QtSystemEnvHost final : public nve::hybrid::HybridSystemEnvHost {
 public:
  QtSystemEnvHost();
  ~QtSystemEnvHost() override;

  QtSystemEnvHost(const QtSystemEnvHost&) = delete;
  QtSystemEnvHost& operator=(const QtSystemEnvHost&) = delete;

  void start_watching(
      NveDirectEventSink sink,
      NveSurfaceToken target = NveSurfaceToken{0u, 0u},
      bool emit_initial = true);
  void stop_watching() noexcept;

  void notify_theme_changed(bool force = false);
  void notify_locale_changed(bool force = false);

  nve::hybrid::RawThemeSnapshot getTheme(NveSurfaceToken surface) override;
  nve::hybrid::LocaleSnapshot getLocale(NveSurfaceToken surface) override;

 private:
  struct Watcher;

  [[nodiscard]] nve::hybrid::RawThemeSnapshot sample_theme() const;
  [[nodiscard]] nve::hybrid::LocaleSnapshot sample_locale() const;

  mutable std::mutex mu_;
  NveDirectEventSink event_sink_{nullptr, nullptr};
  NveSurfaceToken event_target_{0u, 0u};
  std::optional<nve::hybrid::RawThemeSnapshot> last_theme_;
  std::optional<nve::hybrid::LocaleSnapshot> last_locale_;
  std::unique_ptr<Watcher> watcher_;
};

}  // namespace nve::system_env_qt
