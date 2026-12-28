#include <nv/network/provider.hpp>
#if defined(NV_HAS_GIO) && NV_HAS_GIO
#include <gio/gio.h>

namespace nv::network {
using hybrid::InterfaceType;

// GTK and Qt both deliver these signals through the thread-default GLib main context.
class GioRoutes final : public RouteCache {
 public:
  explicit GioRoutes(NvDirectEventSink sink) : RouteCache(sink) {
    g_dbus_proxy_new_for_bus(G_BUS_TYPE_SYSTEM, G_DBUS_PROXY_FLAGS_DO_NOT_AUTO_START,
        nullptr, "org.freedesktop.NetworkManager", "/org/freedesktop/NetworkManager",
        "org.freedesktop.NetworkManager", nullptr, [](GObject*, GAsyncResult* result, gpointer data) {
          std::unique_ptr<std::weak_ptr<GioRoutes*>> weak(static_cast<std::weak_ptr<GioRoutes*>*>(data));
          auto* manager = g_dbus_proxy_new_for_bus_finish(result, nullptr);
          if (!manager) return;
          const auto live = weak->lock();
          if (!live) { g_object_unref(manager); return; }
          auto* self = *live;
          self->manager_ = manager;
          g_signal_connect(manager, "g-properties-changed", G_CALLBACK(properties), self);
          self->refresh();
        }, new std::weak_ptr<GioRoutes*>(lifetime_));
    g_signal_connect(monitor_, "notify", G_CALLBACK(notify), this);
    refresh();
  }
  ~GioRoutes() override {
    g_signal_handlers_disconnect_by_data(monitor_, this);
    if (manager_) {
      g_signal_handlers_disconnect_by_data(manager_, this);
      g_object_unref(manager_);
    }
  }

 private:
  static void notify(GObject*, GParamSpec*, gpointer self) { static_cast<GioRoutes*>(self)->refresh(); }
  static void properties(GDBusProxy*, GVariant*, const gchar* const*, gpointer self) {
    static_cast<GioRoutes*>(self)->refresh();
  }
  void refresh() {
    const bool online = g_network_monitor_get_network_available(monitor_);
    const bool metered = online && g_network_monitor_get_network_metered(monitor_);
    auto link = online ? InterfaceType::Other : InterfaceType::None;
    if (online && manager_) {
      auto* value = g_dbus_proxy_get_cached_property(manager_, "PrimaryConnectionType");
      if (value && g_variant_is_of_type(value, G_VARIANT_TYPE_STRING)) {
        const std::string_view type(g_variant_get_string(value, nullptr));
        if (type == "802-11-wireless") link = InterfaceType::Wifi;
        else if (type == "802-3-ethernet") link = InterfaceType::Ethernet;
        else if (type == "gsm" || type == "cdma") link = InterfaceType::Cellular;
        else if (type == "loopback") link = InterfaceType::Loopback;
      }
      if (value) g_variant_unref(value);
    }
    update({online, link, metered, false, metered});
  }
  std::shared_ptr<GioRoutes*> lifetime_ = std::make_shared<GioRoutes*>(this);
  GNetworkMonitor* monitor_ = g_network_monitor_get_default();
  GDBusProxy* manager_ = nullptr;
};

std::unique_ptr<hybrid::NetworkProvider> make_linux_host(NvDirectEventSink sink) {
  return std::make_unique<GioRoutes>(sink);
}
}  // namespace nv::network
#else
namespace nv::network {
std::unique_ptr<hybrid::NetworkProvider> make_linux_host(NvDirectEventSink sink) {
  return std::make_unique<RouteCache>(sink);
}
}  // namespace nv::network
#endif
