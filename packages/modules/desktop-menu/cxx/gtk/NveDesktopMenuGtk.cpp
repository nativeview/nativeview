#include "NveDesktopMenuGtk.hpp"
#include "NveDesktopMenuGtkSni.hpp"

#include <algorithm>
#include <cmath>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

#include <gio/gio.h>
#include <nve/desktop_menu/desktop_menu_common.hpp>
#include <nve/os_modules/ui_dispatch_gtk.hpp>

namespace nve::desktop_menu {
namespace {

using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::TrayIconSpec;

struct BuiltGtkMenu;

struct ActionRecord {
  std::shared_ptr<SinkGuard> sink_guard;
  NveSurfaceToken surface_override{0u, 0u};
  BuiltGtkMenu* owner_menu = nullptr;
  MenuEventSource source = MenuEventSource::AppMenuBar;
  uint64_t window_id = 0u;
  uint32_t item_id = 0u;
  uint32_t parent_id = 0u;
  MenuItemKind kind = MenuItemKind::Action;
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

struct WindowAttachment {
  GtkWidget* window = nullptr;
  GtkWidget* popover_parent = nullptr;
  GtkWidget* menu_bar_box = nullptr;
  GtkWidget* menu_bar = nullptr;
  BuiltGtkMenu menu;
};

}  // namespace

struct GtkDesktopMenuHost::Impl {
  struct PopupBundle {
    Impl* owner = nullptr;
    std::shared_ptr<SinkGuard> sink_guard;
    NveSurfaceToken target{0u, 0u};
    uint64_t request_id = 0u;
    BuiltGtkMenu menu;
    GtkWidget* popover = nullptr;
    gulong closed_handler_id = 0ul;
  };

  std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate;
  std::shared_ptr<SinkGuard> sink_guard;
  GtkApplication* app = nullptr;
  bool applied_app_menubar = false;
  mutable std::mutex mu;
  BuiltGtkMenu app_menu;
  std::unordered_map<uint64_t, WindowAttachment> windows;
  std::vector<PopupBundle*> active_popups;
  gtk_detail::SniTrayManager sni;

  Impl(NveDirectEventSink sink, GtkApplication* application,
       std::shared_ptr<nve::os_modules::UiDispatchGate> gate)
      : dispatch_gate(gate ? std::move(gate) : std::make_shared<nve::os_modules::UiDispatchGate>()),
        sink_guard(std::make_shared<SinkGuard>(sink)),
        app(application),
        sni(sink_guard) {
    if (nve::os_modules::is_on_gtk_main_thread(*dispatch_gate)) {
      sni.start_watch_on_main();
    }
  }

  ~Impl() { shutdown_all(); }

  static void on_simple_action_activate(GSimpleAction* action, GVariant*, gpointer user_data) {
    auto* rec = static_cast<ActionRecord*>(user_data);
    if (!rec || !rec->sink_guard) return;
    if (rec->kind == MenuItemKind::Checkbox) {
      rec->checked = !rec->checked;
      g_simple_action_set_state(action, g_variant_new_boolean(rec->checked ? TRUE : FALSE));
    } else if (rec->kind == MenuItemKind::Radio) {
      if (rec->owner_menu && rec->radio_group != 0u) {
        for (const auto& sib : rec->owner_menu->records) {
          if (sib && sib->kind == MenuItemKind::Radio && sib->parent_id == rec->parent_id &&
              sib->radio_group == rec->radio_group) {
            const bool is_target = (sib.get() == rec);
            sib->checked = is_target;
            if (sib->action) {
              g_simple_action_set_state(sib->action, g_variant_new_boolean(is_target ? TRUE : FALSE));
            }
          }
        }
      } else {
        rec->checked = true;
        g_simple_action_set_state(action, g_variant_new_boolean(TRUE));
      }
    }
    (void)rec->sink_guard->emit_menu_action(rec->source, rec->window_id, rec->item_id, rec->surface_override);
  }

  void build_into_on_main(BuiltGtkMenu& out, const std::vector<MenuItemSpec>& items,
                          MenuEventSource source, uint64_t window_id, const char* action_prefix,
                          NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u}) {
    out.clear(source == MenuEventSource::AppMenuBar ? app : nullptr);
    out.root = g_menu_new();
    out.group = g_simple_action_group_new();

    struct Container {
      GMenu* outer = nullptr;
      GMenu* current_section = nullptr;
    };
    std::unordered_map<uint32_t, Container> containers;
    containers.emplace(0u, Container{out.root, out.root});
    std::vector<GMenu*> temp_unrefs;

    for (const auto& spec : items) {
      auto cit = containers.find(spec.parentId);
      if (cit == containers.end()) {
        for (GMenu* m : temp_unrefs) g_object_unref(m);
        out.clear(source == MenuEventSource::AppMenuBar ? app : nullptr);
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "missing parent submenu");
      }
      auto& container = cit->second;
      if (spec.kind == MenuItemKind::Separator) {
        GMenu* sec = g_menu_new();
        g_menu_append_section(container.outer, nullptr, G_MENU_MODEL(sec));
        container.current_section = sec;
        temp_unrefs.push_back(sec);
        continue;
      }

      const std::string raw_label =
          spec.label.empty() && spec.kind == MenuItemKind::Predefined
              ? predefined_role_default_label(spec.role)
              : spec.label;
      const std::string escaped_label = escape_mnemonic_underscore(raw_label);

      if (spec.kind == MenuItemKind::Submenu) {
        GMenu* sub = g_menu_new();
        const int pos = g_menu_model_get_n_items(G_MENU_MODEL(container.current_section));
        g_menu_append_submenu(container.current_section, escaped_label.c_str(), G_MENU_MODEL(sub));
        containers.emplace(spec.id, Container{sub, sub});

        auto rec = std::make_unique<ActionRecord>();
        rec->sink_guard = sink_guard;
        rec->surface_override = surface_override;
        rec->owner_menu = &out;
        rec->source = source;
        rec->window_id = window_id;
        rec->item_id = spec.id;
        rec->parent_id = spec.parentId;
        rec->kind = MenuItemKind::Submenu;
        rec->parent_menu = G_MENU(g_object_ref(container.current_section));
        rec->submenu_model = G_MENU(g_object_ref(sub));
        rec->menu_position = pos;
        rec->label = raw_label;
        rec->enabled = spec.enabled;
        out.by_id.emplace(spec.id, rec.get());
        out.records.push_back(std::move(rec));

        temp_unrefs.push_back(sub);
        continue;
      }

      const std::string short_name = "item_" + std::to_string(spec.id);
      const std::string full_name = std::string(action_prefix) + "." + short_name;

      GSimpleAction* action =
          (spec.kind == MenuItemKind::Checkbox || spec.kind == MenuItemKind::Radio)
              ? g_simple_action_new_stateful(short_name.c_str(), nullptr,
                                             g_variant_new_boolean(spec.checked ? TRUE : FALSE))
              : g_simple_action_new(short_name.c_str(), nullptr);
      g_simple_action_set_enabled(action, spec.enabled ? TRUE : FALSE);

      auto rec = std::make_unique<ActionRecord>();
      rec->sink_guard = sink_guard;
      rec->surface_override = surface_override;
      rec->owner_menu = &out;
      rec->source = source;
      rec->window_id = window_id;
      rec->item_id = spec.id;
      rec->parent_id = spec.parentId;
      rec->kind = spec.kind;
      rec->radio_group = spec.radioGroup;
      rec->action = action;
      rec->parent_menu = G_MENU(g_object_ref(container.current_section));
      rec->menu_position = g_menu_model_get_n_items(G_MENU_MODEL(container.current_section));
      rec->action_name = full_name;
      rec->label = raw_label;
      rec->enabled = spec.enabled;
      rec->checked = spec.checked;

      g_signal_connect(action, "activate", G_CALLBACK(on_simple_action_activate), rec.get());
      g_action_map_add_action(G_ACTION_MAP(out.group), G_ACTION(action));
      g_object_unref(action);

      GMenuItem* mitem = g_menu_item_new(escaped_label.c_str(), full_name.c_str());
      if (!spec.accelerator.empty()) {
        if (const auto parsed = parse_accelerator(spec.accelerator); parsed.has_value()) {
          rec->gtk_accel = format_accelerator_gtk(*parsed);
          g_menu_item_set_attribute(mitem, "accel", "s", rec->gtk_accel.c_str());
          if (app != nullptr && source == MenuEventSource::AppMenuBar) {
            const char* accels[] = {rec->gtk_accel.c_str(), nullptr};
            gtk_application_set_accels_for_action(app, full_name.c_str(), accels);
            out.registered_app_accels.push_back(full_name);
          }
        }
      }
      g_menu_append_item(container.current_section, mitem);
      g_object_unref(mitem);

      out.by_id.emplace(spec.id, rec.get());
      out.records.push_back(std::move(rec));
    }

    for (GMenu* m : temp_unrefs) g_object_unref(m);
  }

  void sync_window_menu_bar_on_main(WindowAttachment& att, bool has_items) {
    if (att.menu_bar_box == nullptr || !GTK_IS_BOX(att.menu_bar_box)) return;
    if (att.menu_bar == nullptr && has_items) {
      att.menu_bar = gtk_popover_menu_bar_new_from_model(G_MENU_MODEL(att.menu.root));
      gtk_box_prepend(GTK_BOX(att.menu_bar_box), att.menu_bar);
    } else if (att.menu_bar != nullptr) {
      gtk_popover_menu_bar_set_menu_model(GTK_POPOVER_MENU_BAR(att.menu_bar),
                                          has_items ? G_MENU_MODEL(att.menu.root) : nullptr);
      gtk_widget_set_visible(att.menu_bar, has_items ? TRUE : FALSE);
    }
  }

  std::vector<ActionRecord*> find_all_records_locked(uint32_t item_id) const {
    std::vector<ActionRecord*> out;
    if (const auto it = app_menu.by_id.find(item_id); it != app_menu.by_id.end()) {
      out.push_back(it->second);
    }
    for (const auto& [_, win] : windows) {
      if (const auto it = win.menu.by_id.find(item_id); it != win.menu.by_id.end()) {
        out.push_back(it->second);
      }
    }
    return out;
  }

  ActionRecord* find_first_record_locked(uint32_t item_id) const {
    if (const auto it = app_menu.by_id.find(item_id); it != app_menu.by_id.end()) {
      return it->second;
    }
    for (const auto& [_, win] : windows) {
      if (const auto it = win.menu.by_id.find(item_id); it != win.menu.by_id.end()) {
        return it->second;
      }
    }
    return nullptr;
  }

  static void detach_window_widgets_on_main(WindowAttachment& win) noexcept {
    if (win.window != nullptr && GTK_IS_WIDGET(win.window)) {
      gtk_widget_insert_action_group(win.window, "nve", nullptr);
      gtk_widget_insert_action_group(win.window, "nvewin", nullptr);
    }
    if (win.menu_bar != nullptr && win.menu_bar_box != nullptr && GTK_IS_BOX(win.menu_bar_box)) {
      gtk_box_remove(GTK_BOX(win.menu_bar_box), win.menu_bar);
      win.menu_bar = nullptr;
    }
  }

  void teardown_on_main() noexcept {
    // 1. Dismiss and destroy every live GtkPopoverMenu so its `closed` signal can never fire after teardown.
    auto popups = std::move(active_popups);
    active_popups.clear();
    for (PopupBundle* b : popups) {
      if (b == nullptr) continue;
      b->owner = nullptr;
      if (b->popover != nullptr) {
        if (b->closed_handler_id != 0ul) {
          g_signal_handler_disconnect(b->popover, b->closed_handler_id);
          b->closed_handler_id = 0ul;
        }
        gtk_popover_popdown(GTK_POPOVER(b->popover));
        gtk_widget_unparent(b->popover);
        b->popover = nullptr;
      }
      delete b;
    }
    // 2. Stop SNI watcher and unregister D-Bus objects.
    sni.stop_on_main();
    // 3. Detach window action groups, remove mounted menu bars, clear app menu & accels.
    std::lock_guard<std::mutex> lock(mu);
    for (auto& [_, win] : windows) {
      detach_window_widgets_on_main(win);
      win.menu.clear(nullptr);
    }
    windows.clear();
    if (app != nullptr && applied_app_menubar) {
      gtk_application_set_menubar(app, nullptr);
      applied_app_menubar = false;
    }
    app_menu.clear(app);
  }

  void shutdown_all() noexcept {
    sink_guard->invalidate();
    if (nve::os_modules::is_on_gtk_main_thread(*dispatch_gate)) {
      teardown_on_main();
    } else if (!dispatch_gate->is_closed()) {
      try {
        nve::os_modules::run_sync_on_gtk_main(dispatch_gate, [this] { teardown_on_main(); });
      } catch (...) {
      }
    }
  }
};

GtkDesktopMenuHost::GtkDesktopMenuHost(NveDirectEventSink event_sink, GtkApplication* app,
                                       std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate)
    : impl_(std::make_unique<Impl>(event_sink, app, std::move(dispatch_gate))) {}

GtkDesktopMenuHost::~GtkDesktopMenuHost() = default;

void GtkDesktopMenuHost::shutdown() noexcept {
  if (impl_) impl_->shutdown_all();
}

void GtkDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  if (impl_) impl_->sink_guard->set_sink(sink);
}

void GtkDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  if (impl_) impl_->sink_guard->set_target_surface(token);
}

void GtkDesktopMenuHost::set_application(GtkApplication* app) noexcept {
  if (!impl_) return;
  try {
    nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [this, app] {
      std::lock_guard<std::mutex> lock(impl_->mu);
      impl_->app = app;
      impl_->sni.start_watch_on_main();
      if (app != nullptr && impl_->app_menu.root != nullptr) {
        gtk_application_set_menubar(app, G_MENU_MODEL(impl_->app_menu.root));
        impl_->applied_app_menubar = true;
      }
    });
  } catch (...) {
  }
}

void GtkDesktopMenuHost::attach_window(uint64_t window_id, GtkWidget* window,
                                       GtkWidget* popover_parent, GtkWidget* menu_bar_box) {
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->sni.start_watch_on_main();
    auto& att = impl_->windows[window_id];
    att.window = window;
    att.popover_parent = popover_parent ? popover_parent : window;
    att.menu_bar_box = menu_bar_box;
    if (window != nullptr) {
      if (impl_->app_menu.group != nullptr) {
        gtk_widget_insert_action_group(window, "nve", G_ACTION_GROUP(impl_->app_menu.group));
        if (GTK_IS_APPLICATION_WINDOW(window)) {
          gtk_application_window_set_show_menubar(GTK_APPLICATION_WINDOW(window), TRUE);
        }
      }
      if (att.menu.group != nullptr) {
        gtk_widget_insert_action_group(window, "nvewin", G_ACTION_GROUP(att.menu.group));
        impl_->sync_window_menu_bar_on_main(att, !att.menu.records.empty());
      }
    }
  });
}

void GtkDesktopMenuHost::detach_window(uint64_t window_id) {
  try {
    nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
      std::lock_guard<std::mutex> lock(impl_->mu);
      if (auto it = impl_->windows.find(window_id); it != impl_->windows.end()) {
        Impl::detach_window_widgets_on_main(it->second);
        impl_->windows.erase(it);
      }
    });
  } catch (...) {
  }
}

DesktopMenuCapabilities GtkDesktopMenuHost::capabilities(NveSurfaceToken) {
  return DesktopMenuCapabilities{
      .hasAppMenuBar = true,
      .hasWindowMenuBar = true,
      .hasNativeContextMenu = true,
      .hasSystemTray = impl_->sni.watcher_present(),
  };
}

void GtkDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->build_into_on_main(impl_->app_menu, items, MenuEventSource::AppMenuBar, 0u, "nve");
    const bool has_items = !items.empty();
    if (impl_->app != nullptr) {
      gtk_application_set_menubar(impl_->app, has_items ? G_MENU_MODEL(impl_->app_menu.root) : nullptr);
      impl_->applied_app_menubar = has_items;
    }
    for (auto& [_, win] : impl_->windows) {
      if (win.window != nullptr) {
        gtk_widget_insert_action_group(win.window, "nve", G_ACTION_GROUP(impl_->app_menu.group));
        if (GTK_IS_APPLICATION_WINDOW(win.window)) {
          gtk_application_window_set_show_menubar(GTK_APPLICATION_WINDOW(win.window),
                                                  has_items ? TRUE : FALSE);
        }
      }
    }
  });
}

void GtkDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint64_t windowId,
                                       const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    auto& att = impl_->windows[windowId];
    impl_->build_into_on_main(att.menu, items, MenuEventSource::WindowMenuBar, windowId, "nvewin");
    if (att.window != nullptr) {
      gtk_widget_insert_action_group(att.window, "nvewin", G_ACTION_GROUP(att.menu.group));
    }
    impl_->sync_window_menu_bar_on_main(att, !items.empty());
  });
}

void GtkDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    auto records = impl_->find_all_records_locked(patch.itemId);
    if (records.empty()) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "menu item id not found");
    }
    for (ActionRecord* rec : records) {
      if (patch.enabled.has_value()) {
        rec->enabled = *patch.enabled;
        if (rec->action != nullptr) {
          g_simple_action_set_enabled(rec->action, *patch.enabled ? TRUE : FALSE);
        }
      }
      if (patch.checked.has_value()) {
        rec->checked = *patch.checked;
        if (rec->action != nullptr &&
            (rec->kind == MenuItemKind::Checkbox || rec->kind == MenuItemKind::Radio)) {
          g_simple_action_set_state(rec->action, g_variant_new_boolean(rec->checked ? TRUE : FALSE));
        }
      }
      if (patch.label.has_value()) {
        rec->label = *patch.label;
        if (rec->parent_menu != nullptr && rec->menu_position >= 0 &&
            rec->menu_position < g_menu_model_get_n_items(G_MENU_MODEL(rec->parent_menu))) {
          const std::string escaped = escape_mnemonic_underscore(rec->label);
          GMenuItem* mitem =
              (rec->kind == MenuItemKind::Submenu && rec->submenu_model != nullptr)
                  ? g_menu_item_new_submenu(escaped.c_str(), G_MENU_MODEL(rec->submenu_model))
                  : g_menu_item_new(escaped.c_str(), rec->action_name.c_str());
          if (rec->kind != MenuItemKind::Submenu && !rec->gtk_accel.empty()) {
            g_menu_item_set_attribute(mitem, "accel", "s", rec->gtk_accel.c_str());
          }
          g_menu_remove(rec->parent_menu, rec->menu_position);
          g_menu_insert_item(rec->parent_menu, rec->menu_position, mitem);
          g_object_unref(mitem);
        }
      }
    }
  });
}

void GtkDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  validate_context_menu_request(req);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    GtkWidget* parent = nullptr;
    auto* bundle = new Impl::PopupBundle();
    bundle->owner = impl_.get();
    bundle->sink_guard = impl_->sink_guard;
    bundle->target = surface;
    bundle->request_id = req.requestId;
    {
      std::lock_guard<std::mutex> lock(impl_->mu);
      if (auto it = impl_->windows.find(req.windowId); it != impl_->windows.end()) {
        parent = it->second.popover_parent ? it->second.popover_parent : it->second.window;
      }
      impl_->build_into_on_main(bundle->menu, req.items, MenuEventSource::ContextMenu, req.windowId,
                                "nvectx", surface);
    }

    if (parent == nullptr) {
      (void)bundle->sink_guard->emit_context_menu_closed(req.requestId, surface);
      delete bundle;
      return;
    }

    // Non-blocking GTK4 GtkPopoverMenu popup (never runs a nested main loop).
    GtkWidget* popover = gtk_popover_menu_new_from_model(G_MENU_MODEL(bundle->menu.root));
    gtk_widget_set_parent(popover, parent);
    gtk_widget_insert_action_group(popover, "nvectx", G_ACTION_GROUP(bundle->menu.group));
    gtk_popover_set_has_arrow(GTK_POPOVER(popover), FALSE);
    GdkRectangle rect{static_cast<int>(std::lround(req.x)), static_cast<int>(std::lround(req.y)), 1, 1};
    gtk_popover_set_pointing_to(GTK_POPOVER(popover), &rect);
    bundle->popover = popover;

    impl_->active_popups.push_back(bundle);
    bundle->closed_handler_id = g_signal_connect(
        popover,
        "closed",
        G_CALLBACK(+[](GtkPopover* pop, gpointer data) {
          auto* b = static_cast<Impl::PopupBundle*>(data);
          if (!b) return;
          if (b->owner != nullptr) {
            auto& list = b->owner->active_popups;
            list.erase(std::remove(list.begin(), list.end(), b), list.end());
          }
          (void)b->sink_guard->emit_context_menu_closed(b->request_id, b->target);
          gtk_widget_unparent(GTK_WIDGET(pop));
          delete b;
        }),
        bundle);
    gtk_popover_popup(GTK_POPOVER(popover));
  });
}

void GtkDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    impl_->sni.set_tray_icon_on_main(spec);
  });
}

void GtkDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
  nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    impl_->sni.remove_tray_icon_on_main(trayId);
  });
}

GMenuModel* GtkDesktopMenuHost::app_menu_model() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->app_menu.root ? G_MENU_MODEL(impl_->app_menu.root) : nullptr;
}
GMenuModel* GtkDesktopMenuHost::window_menu_model(uint64_t window_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  const auto it = impl_->windows.find(window_id);
  return (it != impl_->windows.end() && it->second.menu.root) ? G_MENU_MODEL(it->second.menu.root) : nullptr;
}
GSimpleAction* GtkDesktopMenuHost::action_for_item(uint32_t item_id) const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_first_record_locked(item_id);
  return rec ? rec->action : nullptr;
}
bool GtkDesktopMenuHost::activate_item_action(uint32_t item_id) {
  return nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    GSimpleAction* action = action_for_item(item_id);
    if (!action || !g_action_get_enabled(G_ACTION(action))) return false;
    g_action_activate(G_ACTION(action), nullptr);
    return true;
  });
}
bool GtkDesktopMenuHost::item_enabled(uint32_t item_id) const {
  return nve::os_modules::run_sync_on_gtk_main(impl_->dispatch_gate, [&] {
    std::lock_guard<std::mutex> lock(impl_->mu);
    ActionRecord* rec = impl_->find_first_record_locked(item_id);
    if (!rec) return false;
    return rec->action != nullptr ? g_action_get_enabled(G_ACTION(rec->action)) != FALSE : rec->enabled;
  });
}
bool GtkDesktopMenuHost::item_checked(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_first_record_locked(item_id);
  return rec && rec->checked;
}
std::string GtkDesktopMenuHost::item_label(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_first_record_locked(item_id);
  return rec ? rec->label : std::string();
}
std::string GtkDesktopMenuHost::item_accel(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_first_record_locked(item_id);
  return rec ? rec->gtk_accel : std::string();
}

}  // namespace nve::desktop_menu
