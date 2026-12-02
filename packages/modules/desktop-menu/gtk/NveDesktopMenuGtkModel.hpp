// Internal GTK4 menu model & `GWeakRef` widget-lifetime wrappers for `NveDesktopMenuGtk.cpp`.
#pragma once

#include <cstdint>
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

#include <gio/gio.h>
#include <gtk/gtk.h>
#include <nve/desktop_menu/desktop_menu_common.hpp>

namespace nve::desktop_menu::gtk_detail {

struct BuiltGtkMenu;

struct ActionRecord {
  std::shared_ptr<SinkGuard> sink_guard;
  NveSurfaceToken surface_override{0u, 0u};
  BuiltGtkMenu* owner_menu = nullptr;
  nve::hybrid::MenuEventSource source = nve::hybrid::MenuEventSource::AppMenuBar;
  uint32_t surface_id = 0u;
  uint32_t item_id = 0u;
  uint32_t parent_id = 0u;
  nve::hybrid::MenuItemKind kind = nve::hybrid::MenuItemKind::Action;
  uint16_t radio_group = 0u;
  GSimpleAction* action = nullptr;  // borrowed while owned by `owner_menu->group`
  GMenu* parent_menu = nullptr;     // reffed while alive
  GMenu* submenu_model = nullptr;   // reffed for MenuItemKind::Submenu
  int menu_position = -1;
  std::string action_name;
  std::string label;      // raw unescaped label
  std::string gtk_accel;  // formatted GTK accel string (preserved across updateItem)
  bool enabled = true;
  bool checked = false;

  ~ActionRecord() {
    if (submenu_model != nullptr) {
      g_object_unref(submenu_model);
      submenu_model = nullptr;
    }
    if (parent_menu != nullptr) {
      g_object_unref(parent_menu);
      parent_menu = nullptr;
    }
  }
};

struct BuiltGtkMenu {
  GMenu* root = nullptr;
  GSimpleActionGroup* group = nullptr;
  std::vector<std::unique_ptr<ActionRecord>> records;
  std::unordered_map<uint32_t, ActionRecord*> by_id;
  std::vector<std::string> registered_app_accels;

  ~BuiltGtkMenu() { clear(nullptr); }

  void clear(GtkApplication* app) {
    if (app != nullptr) {
      const char* empty[] = {nullptr};
      for (const std::string& full_name : registered_app_accels) {
        gtk_application_set_accels_for_action(app, full_name.c_str(), empty);
      }
    }
    registered_app_accels.clear();
    by_id.clear();
    records.clear();
    if (group != nullptr) {
      g_object_unref(group);
      group = nullptr;
    }
    if (root != nullptr) {
      g_object_unref(root);
      root = nullptr;
    }
  }
};

/// Movable RAII `GWeakRef` wrapper so GTK4 widget finalization automatically nulls borrowed pointers.
struct WeakGtkWidget {
  GWeakRef ref{};
  WeakGtkWidget() noexcept { g_weak_ref_init(&ref, nullptr); }
  ~WeakGtkWidget() { g_weak_ref_clear(&ref); }
  WeakGtkWidget(const WeakGtkWidget&) = delete;
  WeakGtkWidget& operator=(const WeakGtkWidget&) = delete;
  WeakGtkWidget(WeakGtkWidget&& o) noexcept {
    gpointer p = g_weak_ref_get(&o.ref);
    g_weak_ref_init(&ref, p);
    if (p) g_object_unref(p);
    g_weak_ref_set(&o.ref, nullptr);
  }
  WeakGtkWidget& operator=(WeakGtkWidget&& o) noexcept {
    if (this != &o) {
      gpointer p = g_weak_ref_get(&o.ref);
      g_weak_ref_set(&ref, p);
      if (p) g_object_unref(p);
      g_weak_ref_set(&o.ref, nullptr);
    }
    return *this;
  }
  void reset(GtkWidget* w = nullptr) noexcept { g_weak_ref_set(&ref, w); }
  [[nodiscard]] GtkWidget* lock() const noexcept {
    return static_cast<GtkWidget*>(g_weak_ref_get(const_cast<GWeakRef*>(&ref)));
  }
};

struct WindowAttachment {
  WeakGtkWidget window;
  WeakGtkWidget popover_parent;
  WeakGtkWidget menu_bar_box;
  WeakGtkWidget menu_bar;
  BuiltGtkMenu menu;
};

}  // namespace nve::desktop_menu::gtk_detail
