// Win32 Direct-FFI SystemEnv host leaf (Registry `AppsUseLightTheme` + `SPI_GETHIGHCONTRAST` +
// `DwmGetColorizationColor` + `GetDpiForWindow` + `WM_SETTINGCHANGE`/`WM_DPICHANGED`).
#pragma once

#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <atomic>
#include <cstdint>
#include <mutex>
#include <optional>
#include <string_view>

namespace nve::system_env_win {

/// Converts a Win32 DPI (`96` = 1.0x) into NVE `scaleFactorX100` (`100` = 1.0x).
[[nodiscard]] uint16_t dpi_to_scale_factor_x100(uint32_t dpi) noexcept;

/// Win32 `HybridSystemEnvHost` sampling Registry theme/accessibility settings, DWM accent color,
/// window DPI, and user locale, pushing retained `theme_changed`/`locale_changed` snapshots on
/// `WM_SETTINGCHANGE` and `WM_DPICHANGED`.
class WinSystemEnvHost final : public nve::hybrid::HybridSystemEnvHost {
 public:
  explicit WinSystemEnvHost(void* owner_hwnd = nullptr) noexcept : owner_hwnd_(owner_hwnd) {}
  ~WinSystemEnvHost() override { stop_watching(); }

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }

  void start_watching(
      NveDirectEventSink sink,
      NveSurfaceToken target = NveSurfaceToken{0u, 0u},
      bool emit_initial = true);
  void stop_watching() noexcept;

  /// Invoked from `WndProc` on `WM_SETTINGCHANGE` (`param` is the UTF-8 lParam string or empty).
  void on_setting_change(std::string_view param);

  /// Invoked from `WndProc` on `WM_DPICHANGED` (with the new DPI, e.g. `HIWORD(wparam)`).
  void on_dpi_changed(uint32_t dpi);

  void notify_theme_changed(bool force = false);
  void notify_locale_changed(bool force = false);

  nve::hybrid::RawThemeSnapshot getTheme(NveSurfaceToken surface) override;
  nve::hybrid::LocaleSnapshot getLocale(NveSurfaceToken surface) override;

 private:
  [[nodiscard]] nve::hybrid::RawThemeSnapshot sample_theme() const;
  [[nodiscard]] nve::hybrid::LocaleSnapshot sample_locale() const;

  std::atomic<void*> owner_hwnd_{nullptr};
  std::atomic<uint32_t> observed_dpi_{96u};
  mutable std::mutex mu_;
  NveDirectEventSink event_sink_{nullptr, nullptr};
  NveSurfaceToken event_target_{0u, 0u};
  std::optional<nve::hybrid::RawThemeSnapshot> last_theme_;
  std::optional<nve::hybrid::LocaleSnapshot> last_locale_;
};

}  // namespace nve::system_env_win
