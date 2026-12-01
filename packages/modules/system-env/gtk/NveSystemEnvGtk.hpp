// GTK4 Direct-FFI SystemEnv host leaf (`org.freedesktop.portal.Settings` + `GtkSettings` + POSIX locale).
#pragma once

#include <gtk/gtk.h>
#include <nve/os_modules/ui_dispatch_gate.hpp>
#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <memory>

namespace nve::system_env_gtk {

/// GTK4 `HybridSystemEnvHost` combining asynchronous `org.freedesktop.portal.Settings` (`GDBus` +
/// `SettingChanged` with v2 `ReadOne` -> v1 `Read` fallback), `GtkSettings` (`notify::*`), and
/// POSIX/GLib locale/timezone metadata, emitting retained `theme_changed` / `locale_changed`
/// snapshots over `NveDirectEventSink`.
class GtkSystemEnvHost final : public nve::hybrid::HybridSystemEnvHost {
 public:
  explicit GtkSystemEnvHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate = nullptr);
  ~GtkSystemEnvHost() override;

  GtkSystemEnvHost(const GtkSystemEnvHost&) = delete;
  GtkSystemEnvHost& operator=(const GtkSystemEnvHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept;

  /// Binds `sink` and attaches `GtkSettings` + non-blocking portal watchers (emitting initial
  /// retained snapshots when `emit_initial` is true).
  void start_watching(
      NveDirectEventSink sink,
      NveSurfaceToken target = NveSurfaceToken{0u, 0u},
      bool emit_initial = true);

  /// Detaches all `GtkSettings` / `GDBus` signal handlers and cancels pending portal probes.
  void stop_watching() noexcept;

  /// Updates the observed display scale factor (e.g. from GTK window/widget scale) and emits
  /// `theme_changed` if the snapshot changed.
  void set_scale_factor(double scale_factor);

  /// Re-samples theme/locale and pushes retained events if changed (or forced).
  void notify_theme_changed(bool force = false);
  void notify_locale_changed(bool force = false);

  nve::hybrid::RawThemeSnapshot getTheme(NveSurfaceToken surface) override;
  nve::hybrid::LocaleSnapshot getLocale(NveSurfaceToken surface) override;

  struct State;  // Opaque; defined in NveSystemEnvGtk.cpp.

 private:
  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  std::shared_ptr<State> state_;
};

}  // namespace nve::system_env_gtk
