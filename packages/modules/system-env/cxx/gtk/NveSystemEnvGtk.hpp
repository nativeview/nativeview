// GTK4 Direct-FFI SystemEnv host leaf (`org.freedesktop.portal.Settings` + `GtkSettings` + POSIX locale).
#pragma once

#include <gtk/gtk.h>
#include <nve/system_env/SystemEnvHybridSpec.generated.hpp>

#include <mutex>
#include <optional>
#include <vector>

namespace nve::system_env_gtk {

/// GTK4 `HybridSystemEnvHost` combining `org.freedesktop.portal.Settings` (`GDBus` +
/// `SettingChanged`), `GtkSettings` (`notify::*`), and POSIX/GLib locale/timezone metadata,
/// emitting retained `theme_changed` / `locale_changed` snapshots over `NveDirectEventSink`.
class GtkSystemEnvHost final : public nve::hybrid::HybridSystemEnvHost {
 public:
  GtkSystemEnvHost();
  ~GtkSystemEnvHost() override;

  GtkSystemEnvHost(const GtkSystemEnvHost&) = delete;
  GtkSystemEnvHost& operator=(const GtkSystemEnvHost&) = delete;

  /// Binds `sink` and immediately attaches `GtkSettings` + portal watchers (and emits initial
  /// retained snapshots when `emit_initial` is true).
  void start_watching(
      NveDirectEventSink sink,
      NveSurfaceToken target = NveSurfaceToken{0u, 0u},
      bool emit_initial = true);

  /// Detaches all `GtkSettings` / `GDBus` signal handlers cleanly.
  void stop_watching() noexcept;

  /// Updates the observed display scale factor (e.g. from GTK window/widget scale) and emits
  /// `theme_changed` if the snapshot changed.
  void set_scale_factor(double scale_factor);

  /// Re-samples theme/locale and pushes retained events if changed (or forced).
  void notify_theme_changed(bool force = false);
  void notify_locale_changed(bool force = false);

  nve::hybrid::RawThemeSnapshot getTheme(NveSurfaceToken surface) override;
  nve::hybrid::LocaleSnapshot getLocale(NveSurfaceToken surface) override;

 private:
  struct PortalState {
    std::optional<nve::hybrid::RawColorScheme> color_scheme;
    std::optional<nve::hybrid::RawContrastLevel> contrast;
    std::optional<uint32_t> accent_rgba;
  };

  static void on_gtk_setting_notify(GObject* object, GParamSpec* pspec, gpointer user_data);
  static void on_portal_setting_changed(
      GDBusConnection* conn,
      const gchar* sender_name,
      const gchar* object_path,
      const gchar* interface_name,
      const gchar* signal_name,
      GVariant* parameters,
      gpointer user_data);

  void query_portal_initial_locked();
  void apply_portal_value_locked(std::string_view key, GVariant* value);
  [[nodiscard]] nve::hybrid::RawThemeSnapshot sample_theme_locked() const;

  mutable std::mutex mu_;
  NveDirectEventSink event_sink_{nullptr, nullptr};
  NveSurfaceToken event_target_{0u, 0u};
  double scale_factor_ = 1.0;
  PortalState portal_;
  std::optional<nve::hybrid::RawThemeSnapshot> last_theme_;
  std::optional<nve::hybrid::LocaleSnapshot> last_locale_;
  GtkSettings* settings_ = nullptr;
  std::vector<gulong> setting_handlers_;
  GDBusConnection* dbus_conn_ = nullptr;
  guint portal_sub_id_ = 0u;
};

}  // namespace nve::system_env_gtk
