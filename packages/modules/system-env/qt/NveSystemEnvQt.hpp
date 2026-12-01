// Qt 6 Direct-FFI SystemEnv host leaf (`QStyleHints` + `QPalette::Accent` + `QLocale` + live events).
#pragma once

#include <nve/os_modules/ui_dispatch_gate.hpp>
#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <atomic>
#include <memory>
#include <mutex>
#include <optional>

namespace nve::system_env_qt {

/// Qt 6 `HybridSystemEnvHost` backed by `QStyleHints::colorScheme()`, `QPalette::Accent`,
/// `QGuiApplication::font()`, primary `QScreen` DPR, `QLocale::system()`, and
/// `QTimeZone::systemTimeZoneId()`, forwarding live appearance/font/screen/locale changes into
/// retained `DirectEventHub` snapshots.
class QtSystemEnvHost final : public nve::hybrid::HybridSystemEnvHost {
 public:
  explicit QtSystemEnvHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate = nullptr);
  ~QtSystemEnvHost() override;

  QtSystemEnvHost(const QtSystemEnvHost&) = delete;
  QtSystemEnvHost& operator=(const QtSystemEnvHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept;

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

  [[nodiscard]] nve::hybrid::RawThemeSnapshot sample_theme_on_ui_thread() const;
  [[nodiscard]] nve::hybrid::LocaleSnapshot sample_locale() const;

  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  mutable std::mutex mu_;
  double baseline_font_pt_ = 0.0;
  NveDirectEventSink event_sink_{nullptr, nullptr};
  NveSurfaceToken event_target_{0u, 0u};
  std::optional<nve::hybrid::RawThemeSnapshot> last_theme_;
  std::optional<nve::hybrid::LocaleSnapshot> last_locale_;
  std::unique_ptr<Watcher> watcher_;
};

}  // namespace nve::system_env_qt
