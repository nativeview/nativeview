#pragma once

#include "NveGtkHost.hpp"

#include <nve/os_modules/managed_window_ops.hpp>

#include <gtk/gtk.h>

#include <cstdint>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace nve::gtk {

using GtkWindowSpec = nve::os_modules::ManagedWindowSpec<std::string>;

class NveGtkWindowManager;

struct GtkSignalCtx {
  NveGtkWindowManager* manager{nullptr};
  uint32_t surface_id{0};
};

struct GtkManagedEntry {
  GtkWindowSpec spec{};
  bool headless_controller{false};
  bool hibernated{false};
  GtkWindow* window{nullptr};
  GtkWidget* root_box{nullptr};
  std::unique_ptr<NveGtkHost> host;
  std::unique_ptr<GtkSignalCtx> signal_ctx;
  gulong close_handler{0};
  gulong active_handler{0};
  gulong unmap_handler{0};
  gulong map_handler{0};
};

/// Multi-window GTK4 lifecycle manager backed by a single `nve::host::WindowManagerHost`.
/// Process residency (`g_application_hold` / `g_application_release`) is owned solely by
/// `GtkAppSceneHost`.
class NveGtkWindowManager
    : public nve::os_modules::ManagedWindowManagerBase<
          NveGtkWindowManager, GtkManagedEntry, GtkWindowSpec> {
  friend class nve::os_modules::ManagedWindowManagerBase<
      NveGtkWindowManager, GtkManagedEntry, GtkWindowSpec>;

 public:
  NveGtkWindowManager() = default;
  ~NveGtkWindowManager();
  NveGtkWindowManager(const NveGtkWindowManager&) = delete;
  NveGtkWindowManager& operator=(const NveGtkWindowManager&) = delete;

  void set_application(GtkApplication* app) noexcept { app_ = app; }

  NveGtkHost* open_window(const GtkWindowSpec& spec, GtkApplication* app = nullptr,
                          bool present = false, bool sync_wm = true);
  NveGtkHost* open_headless_controller(uint32_t surface_id, bool sync_wm = true);

  GtkWindow* window_for_surface(uint32_t surface_id) const noexcept;
  GtkWidget* root_box_for_surface(uint32_t surface_id) const noexcept;
  NveGtkHost* host_for_surface(uint32_t surface_id) noexcept;
  const NveGtkHost* host_for_surface(uint32_t surface_id) const noexcept;

  bool set_bounds(uint32_t surface_id, int x, int y, int width, int height, bool sync_wm = true);
  bool set_bounds(uint32_t surface_id, int width, int height);

 private:
  using Entry = GtkManagedEntry;

  bool apply_managed_bounds(uint32_t sid, int x, int y, int w, int h, bool sync) {
    return set_bounds(sid, x, y, w, h, sync);
  }
  nve::host::HostSession* session_for_entry(Entry& e) noexcept {
    return e.host != nullptr ? &e.host->session() : nullptr;
  }
  void native_hibernate(Entry& e);
  void native_show(Entry& e);
  void native_focus(Entry& e);
  bool native_set_title(Entry& e, std::string_view title);
  void teardown_closed_ids(const std::vector<uint32_t>& closed_ids, bool notify_closed);

  static gboolean on_gtk_close_request(GtkWindow* window, gpointer user_data);
  static void on_gtk_active_notify(GObject* object, GParamSpec* pspec, gpointer user_data);
  static void on_gtk_unmap(GtkWidget* widget, gpointer user_data);
  static void on_gtk_map(GtkWidget* widget, gpointer user_data);

  GtkApplication* app_{nullptr};
};

}  // namespace nve::gtk
