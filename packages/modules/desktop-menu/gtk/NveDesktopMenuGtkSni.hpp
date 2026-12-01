// Pure GIO `GDBus` org.kde.StatusNotifierItem manager for `GtkDesktopMenuHost`
// (async `g_bus_watch_name` watcher, zero GTK3 / `libappindicator`, zero blocking IPC in `capabilities()`).
#pragma once

#include <atomic>
#include <cstdint>
#include <memory>
#include <mutex>
#include <string>
#include <unordered_map>

#include <gio/gio.h>

#include <nve/desktop_menu/desktop_menu_common.hpp>

namespace nve::desktop_menu::gtk_detail {

struct SniTrayEntry {
  uint32_t tray_id = 0u;
  nve::hybrid::TrayIconSpec spec;
  guint reg_id = 0u;
  std::string object_path;
};

struct SniSharedState {
  std::shared_ptr<SinkGuard> sink_guard;
  std::mutex mu;
  std::atomic<bool> watcher_present{false};
  std::unordered_map<uint32_t, std::unique_ptr<SniTrayEntry>> trays;

  explicit SniSharedState(std::shared_ptr<SinkGuard> guard) : sink_guard(std::move(guard)) {}
};

class SniTrayManager final {
 public:
  explicit SniTrayManager(std::shared_ptr<SinkGuard> sink_guard);
  ~SniTrayManager();

  SniTrayManager(const SniTrayManager&) = delete;
  SniTrayManager& operator=(const SniTrayManager&) = delete;

  /// Starts async `g_bus_watch_name` monitoring for `org.kde.StatusNotifierWatcher` (GTK main thread).
  void start_watch_on_main() noexcept;
  /// Stops watcher and unregisters all SNI D-Bus objects (GTK main thread).
  void stop_on_main() noexcept;

  /// Lock-free atomic check — never performs synchronous D-Bus IPC.
  [[nodiscard]] bool watcher_present() const noexcept {
    return shared_->watcher_present.load(std::memory_order_acquire);
  }

  /// Registers or updates an SNI tray icon on the GTK main thread.
  void set_tray_icon_on_main(const nve::hybrid::TrayIconSpec& spec);
  /// Removes an SNI tray icon on the GTK main thread.
  void remove_tray_icon_on_main(uint32_t tray_id);

 private:
  static void on_watcher_appeared(GDBusConnection* conn, const gchar* name, const gchar* name_owner,
                                  gpointer user_data);
  static void on_watcher_vanished(GDBusConnection* conn, const gchar* name, gpointer user_data);
  static void on_sni_method_call(GDBusConnection* conn, const gchar* sender, const gchar* object_path,
                                 const gchar* interface_name, const gchar* method_name, GVariant* params,
                                 GDBusMethodInvocation* invocation, gpointer user_data);
  static GVariant* on_sni_get_property(GDBusConnection* conn, const gchar* sender, const gchar* object_path,
                                       const gchar* interface_name, const gchar* property_name, GError** error,
                                       gpointer user_data);

  std::shared_ptr<SniSharedState> shared_;
  guint watch_id_ = 0u;
  GDBusConnection* dbus_conn_ = nullptr;
  GDBusNodeInfo* sni_node_info_ = nullptr;
};

}  // namespace nve::desktop_menu::gtk_detail
