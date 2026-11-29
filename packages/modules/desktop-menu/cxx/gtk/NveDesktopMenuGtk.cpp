#include "NveDesktopMenuGtk.hpp"

#include <algorithm>
#include <cmath>
#include <mutex>
#include <unordered_map>
#include <utility>
#include <vector>

#include <gio/gio.h>
#include <nve/desktop_menu/desktop_menu_common.hpp>

namespace nve::desktop_menu {
namespace {

using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::DesktopMenuHostRegistration;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::TrayIconSpec;
using nve::hybrid::TrayTrigger;

// Minimal GDBus introspection XML for org.kde.StatusNotifierItem (pure GIO, zero GTK3/libappindicator).
constexpr const char* kSniIntrospectionXml = R"(
<node>
  <interface name='org.kde.StatusNotifierItem'>
    <method name='Activate'>
      <arg type='i' name='x' direction='in'/>
      <arg type='i' name='y' direction='in'/>
    </method>
    <method name='SecondaryActivate'>
      <arg type='i' name='x' direction='in'/>
      <arg type='i' name='y' direction='in'/>
    </method>
    <method name='ContextMenu'>
      <arg type='i' name='x' direction='in'/>
      <arg type='i' name='y' direction='in'/>
    </method>
    <property name='Category' type='s' access='read'/>
    <property name='Id' type='s' access='read'/>
    <property name='Title' type='s' access='read'/>
    <property name='Status' type='s' access='read'/>
    <property name='ToolTip' type='(sa(iiay)ss)' access='read'/>
    <property name='IconPixmap' type='a(iiay)' access='read'/>
    <property name='ItemIsMenu' type='b' access='read'/>
  </interface>
</node>
)";

struct BuiltGtkMenu;

struct ActionRecord {
  GtkDesktopMenuHost* host = nullptr;
  BuiltGtkMenu* owner_menu = nullptr;
  MenuEventSource source = MenuEventSource::AppMenuBar;
  uint64_t window_id = 0u;
  uint32_t item_id = 0u;
  uint32_t parent_id = 0u;
  MenuItemKind kind = MenuItemKind::Action;
  uint16_t radio_group = 0u;
  GSimpleAction* action = nullptr;  // borrowed while owned by action group
  GMenu* parent_menu = nullptr;
  int menu_position = -1;
  std::string action_name;
  std::string label;
  bool checked = false;
};

struct BuiltGtkMenu {
  GMenu* root = nullptr;
  GSimpleActionGroup* group = nullptr;
  std::vector<std::unique_ptr<ActionRecord>> records;
  std::unordered_map<uint32_t, ActionRecord*> by_id;

  ~BuiltGtkMenu() { clear(); }

  void clear() {
    by_id.clear();
    records.clear();
    if (group) {
      g_object_unref(group);
      group = nullptr;
    }
    if (root) {
      g_object_unref(root);
      root = nullptr;
    }
  }
};

struct WindowAttachment {
  GtkWidget* window = nullptr;
  GtkWidget* popover_parent = nullptr;
  BuiltGtkMenu menu;
};

struct SniTrayEntry {
  uint32_t tray_id = 0u;
  TrayIconSpec spec;
  guint reg_id = 0u;
  std::string object_path;
};

bool probe_sni_watcher_present(GDBusConnection** out_conn = nullptr) {
  GError* err = nullptr;
  GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, nullptr, &err);
  if (err) {
    g_error_free(err);
    err = nullptr;
  }
  if (!conn) return false;

  GVariant* res = g_dbus_connection_call_sync(
      conn,
      "org.freedesktop.DBus",
      "/org/freedesktop/DBus",
      "org.freedesktop.DBus",
      "NameHasOwner",
      g_variant_new("(s)", "org.kde.StatusNotifierWatcher"),
      G_VARIANT_TYPE("(b)"),
      G_DBUS_CALL_FLAGS_NONE,
      200,
      nullptr,
      &err);
  if (err) {
    g_error_free(err);
    g_object_unref(conn);
    return false;
  }
  gboolean has_owner = FALSE;
  if (res) {
    g_variant_get(res, "(b)", &has_owner);
    g_variant_unref(res);
  }
  if (has_owner && out_conn) {
    *out_conn = conn;
    return true;
  }
  g_object_unref(conn);
  return has_owner != FALSE;
}

}  // namespace

struct GtkDesktopMenuHost::Impl {
  GtkDesktopMenuHost* owner = nullptr;
  GtkApplication* app = nullptr;
  mutable std::mutex mu;
  NveDirectEventSink event_sink{nullptr, nullptr};
  NveSurfaceToken target_surface{0u, 0u};
  BuiltGtkMenu app_menu;
  std::unordered_map<uint64_t, WindowAttachment> windows;
  std::unordered_map<uint32_t, std::unique_ptr<SniTrayEntry>> trays;
  GDBusConnection* dbus_conn = nullptr;
  GDBusNodeInfo* sni_node_info = nullptr;

  Impl(GtkDesktopMenuHost* o, NveDirectEventSink sink, GtkApplication* application)
      : owner(o), app(application), event_sink(sink) {}

  ~Impl() {
    clear_trays();
    app_menu.clear();
    windows.clear();
    if (sni_node_info) {
      g_dbus_node_info_unref(sni_node_info);
      sni_node_info = nullptr;
    }
    if (dbus_conn) {
      g_object_unref(dbus_conn);
      dbus_conn = nullptr;
    }
  }

  void clear_trays() {
    if (dbus_conn) {
      for (auto& [_, entry] : trays) {
        if (entry && entry->reg_id != 0u) {
          g_dbus_connection_unregister_object(dbus_conn, entry->reg_id);
          entry->reg_id = 0u;
        }
      }
    }
    trays.clear();
  }

  void emit_action(const ActionRecord& rec) {
    NveDirectEventSink sink{};
    NveSurfaceToken surface{};
    {
      std::lock_guard<std::mutex> lock(mu);
      sink = event_sink;
      surface = target_surface;
    }
    (void)DesktopMenuHostRegistration::pushMenuAction(
        sink, surface, rec.source, rec.window_id, rec.item_id);
  }

  void emit_tray(uint32_t tray_id, TrayTrigger trigger, float x, float y) {
    NveDirectEventSink sink{};
    NveSurfaceToken surface{};
    {
      std::lock_guard<std::mutex> lock(mu);
      sink = event_sink;
      surface = target_surface;
    }
    (void)DesktopMenuHostRegistration::pushTrayActivated(sink, surface, tray_id, trigger, x, y);
  }

  static void on_simple_action_activate(GSimpleAction* action, GVariant*, gpointer user_data) {
    auto* rec = static_cast<ActionRecord*>(user_data);
    if (!rec || !rec->host) return;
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
    rec->host->impl_->emit_action(*rec);
  }

  void build_into(BuiltGtkMenu& out, const std::vector<MenuItemSpec>& items, MenuEventSource source,
                  uint64_t window_id, const char* action_prefix) {
    out.clear();
    out.root = g_menu_new();
    out.group = g_simple_action_group_new();

    // Each submenu container tracks its current `GMenu*` section so separators split sections cleanly.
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
        out.clear();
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

      const std::string label =
          spec.label.empty() && spec.kind == MenuItemKind::Predefined
              ? predefined_role_default_label(spec.role)
              : spec.label;

      if (spec.kind == MenuItemKind::Submenu) {
        GMenu* sub = g_menu_new();
        g_menu_append_submenu(container.current_section, label.c_str(), G_MENU_MODEL(sub));
        containers.emplace(spec.id, Container{sub, sub});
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
      rec->host = owner;
      rec->owner_menu = &out;
      rec->source = source;
      rec->window_id = window_id;
      rec->item_id = spec.id;
      rec->parent_id = spec.parentId;
      rec->kind = spec.kind;
      rec->radio_group = spec.radioGroup;
      rec->action = action;
      rec->parent_menu = container.current_section;
      rec->menu_position = g_menu_model_get_n_items(G_MENU_MODEL(container.current_section));
      rec->action_name = full_name;
      rec->label = label;
      rec->checked = spec.checked;

      g_signal_connect(action, "activate", G_CALLBACK(on_simple_action_activate), rec.get());
      g_action_map_add_action(G_ACTION_MAP(out.group), G_ACTION(action));
      g_object_unref(action);

      GMenuItem* mitem = g_menu_item_new(label.c_str(), full_name.c_str());
      if (!spec.accelerator.empty()) {
        if (const auto parsed = parse_accelerator(spec.accelerator); parsed.has_value()) {
          const std::string gtk_accel = format_accelerator_gtk(*parsed);
          g_menu_item_set_attribute(mitem, "accel", "s", gtk_accel.c_str());
          if (app && source == MenuEventSource::AppMenuBar) {
            const char* accels[] = {gtk_accel.c_str(), nullptr};
            gtk_application_set_accels_for_action(app, full_name.c_str(), accels);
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

  ActionRecord* find_record_locked(uint32_t item_id) const {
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

  static void on_sni_method_call(GDBusConnection*, const gchar*, const gchar*, const gchar*,
                                 const gchar* method_name, GVariant* params,
                                 GDBusMethodInvocation* invocation, gpointer user_data) {
    auto* entry = static_cast<std::pair<Impl*, uint32_t>*>(user_data);
    gint32 x = 0;
    gint32 y = 0;
    if (params && g_variant_is_of_type(params, G_VARIANT_TYPE("(ii)"))) {
      g_variant_get(params, "(ii)", &x, &y);
    }
    if (entry && entry->first) {
      TrayTrigger trigger = TrayTrigger::LeftClick;
      if (g_strcmp0(method_name, "ContextMenu") == 0 ||
          g_strcmp0(method_name, "SecondaryActivate") == 0) {
        trigger = TrayTrigger::RightClick;
      }
      entry->first->emit_tray(entry->second, trigger, static_cast<float>(x), static_cast<float>(y));
    }
    g_dbus_method_invocation_return_value(invocation, nullptr);
  }

  static GVariant* on_sni_get_property(GDBusConnection*, const gchar*, const gchar*, const gchar*,
                                       const gchar* property_name, GError**, gpointer user_data) {
    auto* entry = static_cast<std::pair<Impl*, uint32_t>*>(user_data);
    if (!entry || !entry->first) return nullptr;
    std::lock_guard<std::mutex> lock(entry->first->mu);
    const auto it = entry->first->trays.find(entry->second);
    if (it == entry->first->trays.end()) return nullptr;
    const TrayIconSpec& spec = it->second->spec;

    if (g_strcmp0(property_name, "Category") == 0) return g_variant_new_string("ApplicationStatus");
    if (g_strcmp0(property_name, "Id") == 0) {
      const std::string id = "nve-tray-" + std::to_string(spec.trayId);
      return g_variant_new_string(id.c_str());
    }
    if (g_strcmp0(property_name, "Title") == 0) return g_variant_new_string(spec.tooltip.c_str());
    if (g_strcmp0(property_name, "Status") == 0) return g_variant_new_string("Active");
    if (g_strcmp0(property_name, "ItemIsMenu") == 0) {
      return g_variant_new_boolean(spec.menuItems.empty() ? FALSE : TRUE);
    }
    if (g_strcmp0(property_name, "IconPixmap") == 0) {
      GVariantBuilder b;
      g_variant_builder_init(&b, G_VARIANT_TYPE("a(iiay)"));
      if (!spec.iconRgba.empty() && spec.iconWidth > 0 && spec.iconHeight > 0) {
        // SNI IconPixmap uses network byte order ARGB32.
        std::vector<uint8_t> argb(spec.iconRgba.size());
        for (size_t i = 0; i + 3 < spec.iconRgba.size(); i += 4) {
          argb[i + 0] = spec.iconRgba[i + 3];
          argb[i + 1] = spec.iconRgba[i + 0];
          argb[i + 2] = spec.iconRgba[i + 1];
          argb[i + 3] = spec.iconRgba[i + 2];
        }
        GVariant* bytes = g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, argb.data(), argb.size(), 1);
        g_variant_builder_add(&b, "(ii@ay)", static_cast<gint32>(spec.iconWidth),
                              static_cast<gint32>(spec.iconHeight), bytes);
      }
      return g_variant_builder_end(&b);
    }
    if (g_strcmp0(property_name, "ToolTip") == 0) {
      GVariantBuilder empty_pix;
      g_variant_builder_init(&empty_pix, G_VARIANT_TYPE("a(iiay)"));
      return g_variant_new("(sa(iiay)ss)", "", &empty_pix, spec.tooltip.c_str(), "");
    }
    return nullptr;
  }
};

GtkDesktopMenuHost::GtkDesktopMenuHost(NveDirectEventSink event_sink, GtkApplication* app)
    : impl_(std::make_unique<Impl>(this, event_sink, app)) {}

GtkDesktopMenuHost::~GtkDesktopMenuHost() = default;

void GtkDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->event_sink = sink;
}

void GtkDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->target_surface = token;
}

void GtkDesktopMenuHost::attach_window(uint64_t window_id, GtkWidget* window,
                                       GtkWidget* popover_parent) {
  std::lock_guard<std::mutex> lock(impl_->mu);
  auto& att = impl_->windows[window_id];
  att.window = window;
  att.popover_parent = popover_parent ? popover_parent : window;
  if (window && att.menu.group) {
    gtk_widget_insert_action_group(window, "win", G_ACTION_GROUP(att.menu.group));
  }
}

void GtkDesktopMenuHost::detach_window(uint64_t window_id) {
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->windows.erase(window_id);
}

DesktopMenuCapabilities GtkDesktopMenuHost::capabilities(NveSurfaceToken) {
  return DesktopMenuCapabilities{
      .hasAppMenuBar = true,
      .hasWindowMenuBar = true,
      .hasNativeContextMenu = true,
      .hasSystemTray = probe_sni_watcher_present(),
  };
}

void GtkDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  std::lock_guard<std::mutex> lock(impl_->mu);
  impl_->build_into(impl_->app_menu, items, MenuEventSource::AppMenuBar, 0u, "nve");
  if (impl_->app) {
    gtk_application_set_menubar(impl_->app, G_MENU_MODEL(impl_->app_menu.root));
    for (auto& [_, win] : impl_->windows) {
      if (win.window) {
        gtk_widget_insert_action_group(win.window, "nve", G_ACTION_GROUP(impl_->app_menu.group));
      }
    }
  }
}

void GtkDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint64_t windowId,
                                       const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  std::lock_guard<std::mutex> lock(impl_->mu);
  auto& att = impl_->windows[windowId];
  impl_->build_into(att.menu, items, MenuEventSource::WindowMenuBar, windowId, "nvewin");
  if (att.window) {
    gtk_widget_insert_action_group(att.window, "nvewin", G_ACTION_GROUP(att.menu.group));
  }
}

void GtkDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_record_locked(patch.itemId);
  if (!rec || !rec->action) {
    throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "menu item id not found");
  }
  if (patch.enabled.has_value()) {
    g_simple_action_set_enabled(rec->action, *patch.enabled ? TRUE : FALSE);
  }
  if (patch.checked.has_value()) {
    rec->checked = *patch.checked;
    if (rec->kind == MenuItemKind::Checkbox || rec->kind == MenuItemKind::Radio) {
      g_simple_action_set_state(rec->action, g_variant_new_boolean(rec->checked ? TRUE : FALSE));
    }
  }
  if (patch.label.has_value()) {
    rec->label = *patch.label;
    if (rec->parent_menu && rec->menu_position >= 0 &&
        rec->menu_position < g_menu_model_get_n_items(G_MENU_MODEL(rec->parent_menu))) {
      g_menu_remove(rec->parent_menu, rec->menu_position);
      g_menu_insert(rec->parent_menu, rec->menu_position, rec->label.c_str(), rec->action_name.c_str());
    }
  }
}

void GtkDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  validate_context_menu_request(req);

  struct PopupBundle {
    Impl* impl = nullptr;
    NveDirectEventSink sink{};
    NveSurfaceToken target{};
    uint64_t request_id = 0u;
    BuiltGtkMenu menu;
    GtkWidget* popover = nullptr;
  };

  GtkWidget* parent = nullptr;
  auto* bundle = new PopupBundle();
  bundle->impl = impl_.get();
  bundle->request_id = req.requestId;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    bundle->sink = impl_->event_sink;
    bundle->target = surface.surface_id != 0u ? surface : impl_->target_surface;
    if (auto it = impl_->windows.find(req.windowId); it != impl_->windows.end()) {
      parent = it->second.popover_parent ? it->second.popover_parent : it->second.window;
    }
    impl_->build_into(bundle->menu, req.items, MenuEventSource::ContextMenu, req.windowId, "nvectx");
  }

  if (!parent) {
    (void)DesktopMenuHostRegistration::pushContextMenuClosed(bundle->sink, bundle->target, req.requestId);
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

  g_signal_connect(
      popover,
      "closed",
      G_CALLBACK(+[](GtkPopover* pop, gpointer data) {
        auto* b = static_cast<PopupBundle*>(data);
        if (!b) return;
        (void)DesktopMenuHostRegistration::pushContextMenuClosed(b->sink, b->target, b->request_id);
        gtk_widget_unparent(GTK_WIDGET(pop));
        delete b;
      }),
      bundle);
  gtk_popover_popup(GTK_POPOVER(popover));
}

void GtkDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  GDBusConnection* conn = nullptr;
  if (!probe_sni_watcher_present(&conn) || !conn) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "StatusNotifierWatcher D-Bus service unavailable");
  }

  std::lock_guard<std::mutex> lock(impl_->mu);
  if (!impl_->dbus_conn) {
    impl_->dbus_conn = conn;
  } else {
    g_object_unref(conn);
  }
  if (!impl_->sni_node_info) {
    GError* err = nullptr;
    impl_->sni_node_info = g_dbus_node_info_new_for_xml(kSniIntrospectionXml, &err);
    if (err) {
      g_error_free(err);
      throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "failed to parse SNI D-Bus XML");
    }
  }

  auto& entry = impl_->trays[spec.trayId];
  if (!entry) {
    entry = std::make_unique<SniTrayEntry>();
    entry->tray_id = spec.trayId;
    entry->object_path = "/StatusNotifierItem/nve_" + std::to_string(spec.trayId);
  }
  entry->spec = spec;

  if (entry->reg_id == 0u) {
    static const GDBusInterfaceVTable kVtable = {
        &Impl::on_sni_method_call,
        &Impl::on_sni_get_property,
        nullptr,
        {nullptr},
    };
    auto* cb_ctx = new std::pair<Impl*, uint32_t>(impl_.get(), spec.trayId);
    GError* err = nullptr;
    entry->reg_id = g_dbus_connection_register_object(
        impl_->dbus_conn,
        entry->object_path.c_str(),
        impl_->sni_node_info->interfaces[0],
        &kVtable,
        cb_ctx,
        +[](gpointer p) { delete static_cast<std::pair<Impl*, uint32_t>*>(p); },
        &err);
    if (err) {
      g_error_free(err);
      throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "failed to register SNI D-Bus object");
    }
    GVariant* reg_res = g_dbus_connection_call_sync(
        impl_->dbus_conn,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
        "RegisterStatusNotifierItem",
        g_variant_new("(s)", entry->object_path.c_str()),
        nullptr,
        G_DBUS_CALL_FLAGS_NONE,
        200,
        nullptr,
        &err);
    if (err) g_error_free(err);
    if (reg_res) g_variant_unref(reg_res);
  }
}

void GtkDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
  std::lock_guard<std::mutex> lock(impl_->mu);
  const auto it = impl_->trays.find(trayId);
  if (it == impl_->trays.end()) {
    throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
  }
  if (impl_->dbus_conn && it->second && it->second->reg_id != 0u) {
    g_dbus_connection_unregister_object(impl_->dbus_conn, it->second->reg_id);
  }
  impl_->trays.erase(it);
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
  ActionRecord* rec = impl_->find_record_locked(item_id);
  return rec ? rec->action : nullptr;
}

bool GtkDesktopMenuHost::activate_item_action(uint32_t item_id) {
  GSimpleAction* action = action_for_item(item_id);
  if (!action || !g_action_get_enabled(G_ACTION(action))) return false;
  g_action_activate(G_ACTION(action), nullptr);
  return true;
}

bool GtkDesktopMenuHost::item_enabled(uint32_t item_id) const {
  GSimpleAction* action = action_for_item(item_id);
  return action && g_action_get_enabled(G_ACTION(action)) != FALSE;
}

bool GtkDesktopMenuHost::item_checked(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(impl_->mu);
  ActionRecord* rec = impl_->find_record_locked(item_id);
  return rec && rec->checked;
}

}  // namespace nve::desktop_menu
