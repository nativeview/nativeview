// GTK4 Direct-FFI SystemEnv host leaf (`org.freedesktop.portal.Settings` + `GtkSettings` + POSIX locale).
#pragma once

#include <gtk/gtk.h>
#include <nv/os_modules/ui_dispatch_gate.hpp>
#include <nv/system_env/SystemEnvHybridSpec.generated.hpp>

#include <memory>

namespace nv::system_env_gtk {

/// GTK4 `HybridSystemEnvHost` combining asynchronous `org.freedesktop.portal.Settings` (`GDBus` +
/// `SettingChanged` with v2 `ReadOne` -> v1 `Read` fallback), `GtkSettings` (`notify::*`), and
/// POSIX/GLib locale/timezone metadata, emitting retained `theme_changed` / `locale_changed`
/// snapshots over `NvDirectEventSink`.
class GtkSystemEnvHost final : public nv::hybrid::HybridSystemEnvHost {
 public:
  explicit GtkSystemEnvHost(std::shared_ptr<nv::os_modules::UiDispatchGate> gate = nullptr);
  ~GtkSystemEnvHost() override;

  GtkSystemEnvHost(const GtkSystemEnvHost&) = delete;
  GtkSystemEnvHost& operator=(const GtkSystemEnvHost&) = delete;

  void set_dispatch_gate(std::shared_ptr<nv::os_modules::UiDispatchGate> gate) noexcept;

  /// Binds `sink` and attaches `GtkSettings` + non-blocking portal watchers (emitting initial
  /// retained snapshots when `emit_initial` is true).
  void start_watching(
      NvDirectEventSink sink,
      NvSurfaceToken target = NvSurfaceToken{0u, 0u},
      bool emit_initial = true);

  /// Detaches all `GtkSettings` / `GDBus` signal handlers and cancels pending portal probes.
  void stop_watching() noexcept;

  /// Updates the observed display scale factor (e.g. from GTK window/widget scale) and emits
  /// `theme_changed` if the snapshot changed.
  void set_scale_factor(double scale_factor);

  /// Re-samples theme/locale and pushes retained events if changed (or forced).
  void notify_theme_changed(bool force = false);
  void notify_locale_changed(bool force = false);

  nv::hybrid::RawThemeSnapshot getTheme(NvSurfaceToken surface) override;
  nv::hybrid::LocaleSnapshot getLocale(NvSurfaceToken surface) override;

  struct State;  // Opaque; defined in NvSystemEnvGtk.cpp.

 private:
  std::shared_ptr<nv::os_modules::UiDispatchGate> gate_;
  std::shared_ptr<State> state_;
};

}  // namespace nv::system_env_gtk
