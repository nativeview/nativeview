#include <nv/permissions/provider.hpp>
#if defined(NV_HAS_GIO) && NV_HAS_GIO
#include <gio/gio.h>
#include <map>

namespace nv::permissions {
using hybrid::Permission;
using hybrid::PermissionState;
namespace {
constexpr auto portal = "org.freedesktop.portal.Desktop";
constexpr auto desktop = "/org/freedesktop/portal/desktop";
constexpr auto store = "org.freedesktop.impl.portal.PermissionStore";
constexpr auto store_path = "/org/freedesktop/impl/portal/PermissionStore";

// Own on the GTK or Qt main context. PermissionStore may be inaccessible
// inside a sandbox. Only a response to AccessCamera proves a fresh grant.
class Portal final : public hybrid::PermissionsProvider {
  GDBusConnection* bus_ = g_bus_get_sync(G_BUS_TYPE_SESSION, nullptr, nullptr);
  NvDirectEventSink sink_;
  std::map<Permission, PermissionState> states_;
  std::map<uint64_t, Answer> requests_;
  guint response_ = 0;
  guint changes_ = 0;
  std::string path_;

  static const char* application_id() {
    if (auto* app = g_application_get_default()) return g_application_get_application_id(app);
    // Qt/Skia under Flatpak have no GApplication.
    const auto* id = g_getenv("FLATPAK_ID");
    return id && g_application_id_is_valid(id) ? id : nullptr;
  }
  static const char* resource(Permission key) {
    switch (key) {
      case Permission::Camera: return "camera";
      case Permission::Microphone: return "microphone";
      case Permission::Notifications: return "notification";
      case Permission::Location: return "location";
      default: return nullptr;
    }
  }

  PermissionState read(Permission key) {
    const auto* id = application_id();
    const auto* name = resource(key);
    const auto fallback = key == Permission::Camera && bus_ ? PermissionState::NotDetermined : PermissionState::Unsupported;
    if (!bus_ || !id || !name) return fallback;
    const auto* table = key == Permission::Notifications ? "notifications" :
                        key == Permission::Location ? "location" : "devices";
    g_autoptr(GVariant) result = g_dbus_connection_call_sync(bus_, store, store_path, store, "Lookup",
        g_variant_new("(ss)", table, name), G_VARIANT_TYPE("(a{sas}v)"), G_DBUS_CALL_FLAGS_NONE, 1500, nullptr, nullptr);
    if (!result) return fallback;
    g_autoptr(GVariant) entries = g_variant_get_child_value(result, 0);
    g_autoptr(GVariant) values = g_variant_lookup_value(entries, id, G_VARIANT_TYPE("as"));
    if (!values || !g_variant_n_children(values)) return PermissionState::NotDetermined;
    const char* permission = nullptr;
    g_variant_get_child(values, 0, "&s", &permission);
    if (g_str_equal(permission, "yes") || g_str_equal(permission, "EXACT")) return PermissionState::Granted;
    if (g_str_equal(permission, "no") || g_str_equal(permission, "NONE")) return PermissionState::Denied;
    if (key == Permission::Location) return PermissionState::Limited;
    return PermissionState::NotDetermined;
  }

  void record(Permission key, PermissionState value) {
    const auto [it, fresh] = states_.try_emplace(key, value);
    if (fresh || it->second == value) return;
    it->second = value;
    if (sink_.emit_fn) hybrid::PermissionsHostRegistration::pushChanged(sink_, {}, key, value);
  }

  static void changed(GDBusConnection*, const char*, const char*, const char*, const char*, GVariant*, void* data) {
    auto& host = *static_cast<Portal*>(data);
    for (const auto& entry : host.states_) host.record(entry.first, host.read(entry.first));
  }

  static void response(GDBusConnection*, const char*, const char*, const char*, const char*, GVariant* args, void* data) {
    auto& host = *static_cast<Portal*>(data);
    guint result = 0;
    g_variant_get_child(args, 0, "u", &result);
    host.finish(result == 0 ? NV_MOD_OK : result == 1 ? NV_MOD_CANCELLED : NV_MOD_IO_ERROR,
                result == 0 ? PermissionState::Granted : PermissionState::Denied);
  }

  void finish(int32_t status, PermissionState value) {
    g_dbus_connection_signal_unsubscribe(bus_, response_);
    response_ = 0;
    auto waiters = std::exchange(requests_, {});
    if (status == NV_MOD_OK) record(Permission::Camera, value);
    for (auto& pair : waiters) pair.second(status, value);
  }

  void close() {
    if (!response_) return;
    g_dbus_connection_signal_unsubscribe(bus_, response_);
    response_ = 0;
    g_dbus_connection_call(bus_, portal, path_.c_str(), "org.freedesktop.portal.Request", "Close", nullptr,
                           nullptr, G_DBUS_CALL_FLAGS_NONE, -1, nullptr, nullptr, nullptr);
  }

 public:
  explicit Portal(NvDirectEventSink sink) : sink_(sink) {
    if (bus_) changes_ = g_dbus_connection_signal_subscribe(bus_, store, store, "Changed", store_path,
        nullptr, G_DBUS_SIGNAL_FLAGS_NONE, changed, this, nullptr);
  }
  ~Portal() override {
    close();
    if (changes_) g_dbus_connection_signal_unsubscribe(bus_, changes_);
    g_clear_object(&bus_);
  }

  void check(NvSurfaceToken, uint64_t, Permission key, Answer done) override {
    const auto state = read(key);
    record(key, state);
    done(NV_MOD_OK, state);
  }

  void request(NvSurfaceToken token, uint64_t id, Permission key, Answer done) override {
    if (!bus_ || key != Permission::Camera) {
      check(token, id, key, std::move(done));
      return;
    }
    const char* unique = g_dbus_connection_get_unique_name(bus_);
    if (!unique || unique[0] != ':' || unique[1] == 0) { done(NV_MOD_IO_ERROR, PermissionState::Unsupported); return; }
    requests_.emplace(id, std::move(done));
    if (response_) return;
    states_.try_emplace(key, PermissionState::NotDetermined);
    const auto handle = "nv" + std::to_string(g_random_int());
    std::string sender = unique + 1;
    std::replace(sender.begin(), sender.end(), '.', '_');
    path_ = std::string(desktop) + "/request/" + sender + "/" + handle;
    response_ = g_dbus_connection_signal_subscribe(bus_, portal, "org.freedesktop.portal.Request", "Response",
        path_.c_str(), nullptr, G_DBUS_SIGNAL_FLAGS_NONE, response, this, nullptr);
    GVariantBuilder opts;
    g_variant_builder_init(&opts, G_VARIANT_TYPE_VARDICT);
    g_variant_builder_add(&opts, "{sv}", "handle_token", g_variant_new_string(handle.c_str()));
    g_autoptr(GVariant) result = g_dbus_connection_call_sync(bus_, portal, desktop, "org.freedesktop.portal.Camera",
        "AccessCamera", g_variant_new("(a{sv})", &opts), G_VARIANT_TYPE("(o)"), G_DBUS_CALL_FLAGS_NONE,
        5000, nullptr, nullptr);
    if (!result) finish(NV_MOD_UNSUPPORTED, PermissionState::Unsupported);
  }

  void cancel(NvSurfaceToken, uint64_t id) override {
    if (requests_.erase(id) && requests_.empty()) close();
  }

  void openAppSettings(NvSurfaceToken, uint64_t, Settings done) override {
    const auto* id = application_id();
    if (!id) { done(NV_MOD_OK, false); return; }
    const char* args[] = {"gnome-control-center", "applications", id, nullptr};
    done(NV_MOD_OK, g_spawn_async(nullptr, const_cast<char**>(args), nullptr, G_SPAWN_SEARCH_PATH,
                                nullptr, nullptr, nullptr, nullptr));
  }
};
}  // namespace

std::unique_ptr<hybrid::PermissionsProvider> make_linux_host(NvDirectEventSink sink) {
  return std::make_unique<Portal>(sink);
}
}  // namespace nv::permissions
#else
namespace nv::permissions {
class PermissionsUnavailable final : public hybrid::PermissionsProvider {
 public:
  void check(NvSurfaceToken, uint64_t, hybrid::Permission, Answer done) override {
    done(NV_MOD_OK, hybrid::PermissionState::Unsupported);
  }
  void request(NvSurfaceToken surface, uint64_t id, hybrid::Permission key, Answer done) override {
    check(surface, id, key, std::move(done));
  }
  void openAppSettings(NvSurfaceToken, uint64_t, Settings done) override { done(NV_MOD_OK, false); }
};
std::unique_ptr<hybrid::PermissionsProvider> make_linux_host(NvDirectEventSink) {
  return std::make_unique<PermissionsUnavailable>();
}
}  // namespace nv::permissions
#endif
