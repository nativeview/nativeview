#include "NveDesktopMenuGtkSni.hpp"

#include <utility>
#include <vector>

namespace nve::desktop_menu::gtk_detail {
namespace {

using nve::hybrid::TrayIconSpec;
using nve::hybrid::TrayTrigger;

// Pure GIO org.kde.StatusNotifierItem introspection XML (zero GTK3 / libappindicator).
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
    <signal name='NewIcon'/>
    <signal name='NewToolTip'/>
    <signal name='NewTitle'/>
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

struct SniCallbackCtx {
  std::shared_ptr<SniSharedState> state;
  uint32_t tray_id = 0u;
};

}  // namespace

SniTrayManager::SniTrayManager(std::shared_ptr<SinkGuard> sink_guard)
    : shared_(std::make_shared<SniSharedState>(std::move(sink_guard))) {}

SniTrayManager::~SniTrayManager() {
  stop_on_main();
}

void SniTrayManager::on_watcher_appeared(GDBusConnection*, const gchar*, const gchar*, gpointer user_data) {
  auto* holder = static_cast<std::shared_ptr<SniSharedState>*>(user_data);
  if (holder && *holder) {
    (*holder)->watcher_present.store(true, std::memory_order_release);
  }
}

void SniTrayManager::on_watcher_vanished(GDBusConnection*, const gchar*, gpointer user_data) {
  auto* holder = static_cast<std::shared_ptr<SniSharedState>*>(user_data);
  if (holder && *holder) {
    (*holder)->watcher_present.store(false, std::memory_order_release);
  }
}

void SniTrayManager::start_watch_on_main() noexcept {
  if (watch_id_ != 0u) return;
  auto* holder = new std::shared_ptr<SniSharedState>(shared_);
  watch_id_ = g_bus_watch_name(
      G_BUS_TYPE_SESSION,
      "org.kde.StatusNotifierWatcher",
      G_BUS_NAME_WATCHER_FLAGS_NONE,
      &SniTrayManager::on_watcher_appeared,
      &SniTrayManager::on_watcher_vanished,
      holder,
      +[](gpointer p) { delete static_cast<std::shared_ptr<SniSharedState>*>(p); });
}

void SniTrayManager::stop_on_main() noexcept {
  if (watch_id_ != 0u) {
    g_bus_unwatch_name(watch_id_);
    watch_id_ = 0u;
  }
  shared_->watcher_present.store(false, std::memory_order_release);
  std::lock_guard<std::mutex> lock(shared_->mu);
  if (dbus_conn_ != nullptr) {
    for (auto& [_, entry] : shared_->trays) {
      if (entry && entry->reg_id != 0u) {
        g_dbus_connection_unregister_object(dbus_conn_, entry->reg_id);
        entry->reg_id = 0u;
      }
    }
  }
  shared_->trays.clear();
  if (sni_node_info_ != nullptr) {
    g_dbus_node_info_unref(sni_node_info_);
    sni_node_info_ = nullptr;
  }
  if (dbus_conn_ != nullptr) {
    g_object_unref(dbus_conn_);
    dbus_conn_ = nullptr;
  }
}

void SniTrayManager::on_sni_method_call(GDBusConnection*, const gchar*, const gchar*, const gchar*,
                                        const gchar* method_name, GVariant* params,
                                        GDBusMethodInvocation* invocation, gpointer user_data) {
  auto* ctx = static_cast<SniCallbackCtx*>(user_data);
  gint32 x = 0;
  gint32 y = 0;
  if (params && g_variant_is_of_type(params, G_VARIANT_TYPE("(ii)"))) {
    g_variant_get(params, "(ii)", &x, &y);
  }
  if (ctx && ctx->state && ctx->state->sink_guard) {
    TrayTrigger trigger = TrayTrigger::LeftClick;
    if (g_strcmp0(method_name, "ContextMenu") == 0 ||
        g_strcmp0(method_name, "SecondaryActivate") == 0) {
      trigger = TrayTrigger::RightClick;
    }
    (void)ctx->state->sink_guard->emit_tray_activated(
        ctx->tray_id, trigger, static_cast<float>(x), static_cast<float>(y));
  }
  g_dbus_method_invocation_return_value(invocation, nullptr);
}

GVariant* SniTrayManager::on_sni_get_property(GDBusConnection*, const gchar*, const gchar*, const gchar*,
                                              const gchar* property_name, GError**, gpointer user_data) {
  auto* ctx = static_cast<SniCallbackCtx*>(user_data);
  if (!ctx || !ctx->state) return nullptr;
  std::lock_guard<std::mutex> lock(ctx->state->mu);
  const auto it = ctx->state->trays.find(ctx->tray_id);
  if (it == ctx->state->trays.end() || !it->second) return nullptr;
  const TrayIconSpec& spec = it->second->spec;

  if (g_strcmp0(property_name, "Category") == 0) return g_variant_new_string("ApplicationStatus");
  if (g_strcmp0(property_name, "Id") == 0) {
    const std::string id = "nve-tray-" + std::to_string(spec.trayId);
    return g_variant_new_string(id.c_str());
  }
  if (g_strcmp0(property_name, "Title") == 0) return g_variant_new_string(spec.tooltip.c_str());
  if (g_strcmp0(property_name, "Status") == 0) return g_variant_new_string("Active");
  // Report ItemIsMenu=FALSE honestly because no com.canonical.dbusmenu tree is exported on D-Bus;
  // panel clicks route through Activate / ContextMenu -> `tray_activated` instead of stalling.
  if (g_strcmp0(property_name, "ItemIsMenu") == 0) return g_variant_new_boolean(FALSE);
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

void SniTrayManager::set_tray_icon_on_main(const TrayIconSpec& spec) {
  start_watch_on_main();
  if (!watcher_present()) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "StatusNotifierWatcher D-Bus service unavailable");
  }
  if (dbus_conn_ == nullptr) {
    GError* err = nullptr;
    dbus_conn_ = g_bus_get_sync(G_BUS_TYPE_SESSION, nullptr, &err);
    if (err != nullptr) {
      g_error_free(err);
    }
    if (dbus_conn_ == nullptr) {
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "D-Bus session bus unavailable");
    }
  }
  if (sni_node_info_ == nullptr) {
    GError* err = nullptr;
    sni_node_info_ = g_dbus_node_info_new_for_xml(kSniIntrospectionXml, &err);
    if (err != nullptr) {
      g_error_free(err);
      throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "failed to parse SNI D-Bus XML");
    }
  }

  std::string object_path;
  bool needs_register = false;
  {
    std::lock_guard<std::mutex> lock(shared_->mu);
    auto& entry = shared_->trays[spec.trayId];
    if (!entry) {
      entry = std::make_unique<SniTrayEntry>();
      entry->tray_id = spec.trayId;
      entry->object_path = "/StatusNotifierItem/nve_" + std::to_string(spec.trayId);
    }
    entry->spec = spec;
    object_path = entry->object_path;
    needs_register = (entry->reg_id == 0u);
  }

  if (needs_register) {
    static const GDBusInterfaceVTable kVtable = {
        &SniTrayManager::on_sni_method_call,
        &SniTrayManager::on_sni_get_property,
        nullptr,
        {nullptr},
    };
    auto* cb_ctx = new SniCallbackCtx{shared_, spec.trayId};
    GError* err = nullptr;
    const guint reg_id = g_dbus_connection_register_object(
        dbus_conn_,
        object_path.c_str(),
        sni_node_info_->interfaces[0],
        &kVtable,
        cb_ctx,
        +[](gpointer p) { delete static_cast<SniCallbackCtx*>(p); },
        &err);
    if (err != nullptr || reg_id == 0u) {
      if (err != nullptr) g_error_free(err);
      // GLib does NOT invoke user_data_free_func when g_dbus_connection_register_object fails (returns 0).
      delete cb_ctx;
      std::lock_guard<std::mutex> lock(shared_->mu);
      shared_->trays.erase(spec.trayId);
      throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "failed to register SNI D-Bus object");
    }
    {
      std::lock_guard<std::mutex> lock(shared_->mu);
      if (auto it = shared_->trays.find(spec.trayId); it != shared_->trays.end() && it->second) {
        it->second->reg_id = reg_id;
      }
    }
    // Async watcher registration so we never block the GTK main loop.
    g_dbus_connection_call(
        dbus_conn_,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
        "RegisterStatusNotifierItem",
        g_variant_new("(s)", object_path.c_str()),
        nullptr,
        G_DBUS_CALL_FLAGS_NONE,
        200,
        nullptr,
        nullptr,
        nullptr);
  } else {
    // Notify panels that icon/title/tooltip properties changed.
    (void)g_dbus_connection_emit_signal(
        dbus_conn_, nullptr, object_path.c_str(), "org.kde.StatusNotifierItem", "NewIcon", nullptr, nullptr);
    (void)g_dbus_connection_emit_signal(
        dbus_conn_, nullptr, object_path.c_str(), "org.kde.StatusNotifierItem", "NewToolTip", nullptr, nullptr);
    (void)g_dbus_connection_emit_signal(
        dbus_conn_, nullptr, object_path.c_str(), "org.kde.StatusNotifierItem", "NewTitle", nullptr, nullptr);
  }
}

void SniTrayManager::remove_tray_icon_on_main(uint32_t tray_id) {
  std::lock_guard<std::mutex> lock(shared_->mu);
  const auto it = shared_->trays.find(tray_id);
  if (it == shared_->trays.end()) {
    throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
  }
  if (dbus_conn_ != nullptr && it->second && it->second->reg_id != 0u) {
    g_dbus_connection_unregister_object(dbus_conn_, it->second->reg_id);
  }
  shared_->trays.erase(it);
}

}  // namespace nve::desktop_menu::gtk_detail
