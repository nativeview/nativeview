#pragma once

#include <nv/gtk/host.hpp>

#include <nv/host/managed_window_ops.hpp>

#include <gtk/gtk.h>

#include <cstdint>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace nv::gtk {

using GtkWindowSpec = nv::host::ManagedWindowSpec<std::string>;

/// Optional shell-injected hooks for platform flyout configuration / repositioning (e.g.
/// `gtk4-layer-shell` wired by `hosts/gtk-shell` from `GtkAppSceneHost`).
struct GtkFlyoutHooks {
  std::function<bool(GtkWindow*, NvWmRect, uint8_t preferred_edge)> configure_flyout;
  std::function<bool(GtkWindow*, NvWmRect, uint8_t preferred_edge)> update_flyout_position;
};

class NvGtkWindowManager;

/// Hides (unmaps) a toplevel so a later `gtk_window_present` shows it again cleanly. On the macOS
/// GDK backend it also drops the window's surface: that backend thaws updates on every show but
/// freezes them only when a surface is created, so re-showing a kept surface logs a
/// `gdk_surface_thaw_updates` CRITICAL (docs/UPSTREAM.md). A fresh surface balances the two.
void hide_toplevel(GtkWindow* window);

struct GtkSignalCtx {
  NvGtkWindowManager* manager{nullptr};
  uint32_t surface_id{0};
};

struct GtkManagedEntry {
  GtkWindowSpec spec{};
  bool headless_controller{false};
  bool hibernated{false};
  GtkWindow* window{nullptr};
  GtkWidget* root_box{nullptr};
  std::unique_ptr<NvGtkHost> host;
  std::unique_ptr<GtkSignalCtx> signal_ctx;
  gulong close_handler{0};
  gulong active_handler{0};
  gulong unmap_handler{0};
  gulong map_handler{0};
};

/// Multi-window GTK4 lifecycle manager backed by a single `nv::host::WindowManagerHost`.
/// Process residency (`g_application_hold` / `g_application_release`) is owned solely by
/// `GtkAppSceneHost`.
class NvGtkWindowManager
    : public nv::host::ManagedWindowManagerBase<
          NvGtkWindowManager, GtkManagedEntry, GtkWindowSpec> {
  friend class nv::host::ManagedWindowManagerBase<
      NvGtkWindowManager, GtkManagedEntry, GtkWindowSpec>;

 public:
  NvGtkWindowManager() = default;
  ~NvGtkWindowManager();
  NvGtkWindowManager(const NvGtkWindowManager&) = delete;
  NvGtkWindowManager& operator=(const NvGtkWindowManager&) = delete;

  using HostInitializer = std::function<void(NvGtkHost&)>;

  void set_application(GtkApplication* app) noexcept { app_ = app; }
  void set_flyout_hooks(GtkFlyoutHooks hooks) { flyout_hooks_ = std::move(hooks); }
  void set_host_initializer(HostInitializer init) { host_initializer_ = std::move(init); }

  NvGtkHost* open_window(const GtkWindowSpec& spec, GtkApplication* app = nullptr,
                          bool present = false, bool sync_wm = true);
  NvGtkHost* open_headless_controller(uint32_t surface_id, bool sync_wm = true);

  GtkWindow* window_for_surface(uint32_t surface_id) const noexcept;
  GtkWidget* root_box_for_surface(uint32_t surface_id) const noexcept;
  NvGtkHost* host_for_surface(uint32_t surface_id) noexcept;
  const NvGtkHost* host_for_surface(uint32_t surface_id) const noexcept;

  bool set_bounds(uint32_t surface_id, int x, int y, int width, int height, bool sync_wm = true);
  bool set_bounds(uint32_t surface_id, int width, int height);

 private:
  using Entry = GtkManagedEntry;

  bool apply_managed_bounds(uint32_t sid, int x, int y, int w, int h, bool sync) {
    return set_bounds(sid, x, y, w, h, sync);
  }
  nv::host::HostSession* session_for_entry(Entry& e) noexcept {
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
  GtkFlyoutHooks flyout_hooks_{};
  HostInitializer host_initializer_{};
};

}  // namespace nv::gtk
