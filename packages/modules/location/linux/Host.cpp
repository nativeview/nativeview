#include <nv/location/provider.hpp>
#include <nv/host/cancel_tracker.hpp>
#if defined(NV_HAS_GIO) && NV_HAS_GIO
#include <gio/gio.h>
#include <atomic>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <functional>
#include <map>
#include <memory>
#include <thread>
#include <utility>
#include <vector>

namespace nv::location {
using hybrid::Accuracy; using hybrid::AuthorizationStatus; using hybrid::GeofenceRegion;
using hybrid::GeofenceTransition; using hybrid::LocationFix; using hybrid::Placemark; using hybrid::WatchConfig;

namespace {
constexpr auto kGeoClue = "org.freedesktop.GeoClue2"; constexpr auto kManagerPath = "/org/freedesktop/GeoClue2/Manager";
constexpr auto kManagerIface = "org.freedesktop.GeoClue2.Manager"; constexpr auto kClientIface = "org.freedesktop.GeoClue2.Client";
constexpr auto kLocationIface = "org.freedesktop.GeoClue2.Location";
constexpr auto kStore = "org.freedesktop.impl.portal.PermissionStore"; constexpr auto kStorePath = "/org/freedesktop/impl/portal/PermissionStore";

struct WatchState { WatchConfig config; bool has_last = false; double last_lat = 0.0, last_lon = 0.0; };
struct FenceState { GeofenceRegion region; int inside = -1; };
struct PendingFix { uint64_t id; std::shared_ptr<std::atomic<bool>> settled; host::CancelTracker::Flag flag; std::function<void(int32_t, LocationFix)> done; };
struct State;
struct SubReq {
  std::mutex mu; std::condition_variable cv; bool done = false; guint id = 0;
  GDBusConnection* bus; std::string path; std::weak_ptr<State> self;
  SubReq(GDBusConnection* b, std::string p, std::weak_ptr<State> s) : bus(G_DBUS_CONNECTION(g_object_ref(b))), path(std::move(p)), self(std::move(s)) {}
};

double read_double(GDBusProxy* p, const char* k, double fb) {
  g_autoptr(GVariant) v = g_dbus_proxy_get_cached_property(p, k);
  return (v && g_variant_is_of_type(v, G_VARIANT_TYPE_DOUBLE)) ? g_variant_get_double(v) : fb;
}
const char* desktop_id() {
  if (auto* app = g_application_get_default()) if (auto* id = g_application_get_application_id(app)) return id;
  const auto* id = g_getenv("FLATPAK_ID"); return (id && *id) ? id : nullptr;
}

struct State : std::enable_shared_from_this<State> {
  NvDirectEventSink sink;
  std::shared_ptr<host::CancelTracker> cancels = std::make_shared<host::CancelTracker>();
  std::mutex mu; std::condition_variable cv;
  GDBusConnection* sys_bus = g_bus_get_sync(G_BUS_TYPE_SYSTEM, nullptr, nullptr);
  GDBusConnection* session_bus = g_bus_get_sync(G_BUS_TYPE_SESSION, nullptr, nullptr);
  GMainContext* loop_ctx = nullptr; GMainLoop* loop = nullptr; std::thread worker;
  std::mutex worker_mu; std::condition_variable worker_cv; bool worker_ready = false;
  std::string client_path; guint signal_sub = 0; uint32_t next_watch = 1;
  bool destroyed = false; std::atomic<bool> started_ok{false}; std::atomic<bool> access_denied{false};
  std::map<uint32_t, WatchState> watches; std::map<std::string, FenceState> fences; std::vector<PendingFix> pending_fixes;

  explicit State(NvDirectEventSink s) : sink(s) {
    loop_ctx = g_main_context_new(); loop = g_main_loop_new(loop_ctx, FALSE);
    worker = std::thread([this] {
      g_main_context_push_thread_default(loop_ctx);
      GSource* idle = g_idle_source_new();
      g_source_set_callback(idle, +[](gpointer data) -> gboolean {
        auto* st = static_cast<State*>(data); { std::lock_guard lock(st->worker_mu); st->worker_ready = true; } st->worker_cv.notify_all(); return G_SOURCE_REMOVE;
      }, this, nullptr);
      g_source_attach(idle, loop_ctx); g_source_unref(idle); g_main_loop_run(loop); g_main_context_pop_thread_default(loop_ctx);
    });
    std::unique_lock lock(worker_mu); worker_cv.wait(lock, [&] { return worker_ready; });
  }
  ~State() { stop_worker(); g_clear_object(&sys_bus); g_clear_object(&session_bus); }
  void stop_worker() {
    if (loop) g_main_loop_quit(loop); if (worker.joinable()) worker.join();
    if (loop) { g_main_loop_unref(loop); loop = nullptr; } if (loop_ctx) { g_main_context_unref(loop_ctx); loop_ctx = nullptr; }
  }
  GDBusConnection* ref_bus() { std::lock_guard lock(mu); return (destroyed || !sys_bus) ? nullptr : G_DBUS_CONNECTION(g_object_ref(sys_bus)); }

  bool has_geoclue() {
    g_autoptr(GDBusConnection) bus = ref_bus(); if (!bus) return false;
    g_autoptr(GVariant) res = g_dbus_connection_call_sync(bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        "NameHasOwner", g_variant_new("(s)", kGeoClue), G_VARIANT_TYPE("(b)"), G_DBUS_CALL_FLAGS_NONE, 1000, nullptr, nullptr);
    gboolean owned = FALSE; if (res) g_variant_get(res, "(b)", &owned); return owned == TRUE;
  }
  AuthorizationStatus portal_status() {
    const auto* id = desktop_id(); if (!session_bus || !id) return AuthorizationStatus::NotDetermined;
    g_autoptr(GVariant) result = g_dbus_connection_call_sync(session_bus, kStore, kStorePath, kStore, "Lookup",
        g_variant_new("(ss)", "location", "location"), G_VARIANT_TYPE("(a{sas}v)"), G_DBUS_CALL_FLAGS_NONE, 1500, nullptr, nullptr);
    if (!result) return AuthorizationStatus::NotDetermined;
    g_autoptr(GVariant) entries = g_variant_get_child_value(result, 0);
    g_autoptr(GVariant) values = g_variant_lookup_value(entries, id, G_VARIANT_TYPE("as"));
    if (!values || !g_variant_n_children(values)) return AuthorizationStatus::NotDetermined;
    const char* permission = nullptr; g_variant_get_child(values, 0, "&s", &permission);
    if (g_str_equal(permission, "yes") || g_str_equal(permission, "EXACT")) return AuthorizationStatus::Granted;
    return (g_str_equal(permission, "no") || g_str_equal(permission, "NONE")) ? AuthorizationStatus::Denied : AuthorizationStatus::Limited;
  }
  AuthorizationStatus current_auth() {
    if (!has_geoclue()) return AuthorizationStatus::Unsupported;
    const auto portal = portal_status(); if (portal != AuthorizationStatus::NotDetermined) return portal;
    return access_denied.load() ? AuthorizationStatus::Denied : started_ok.load() ? AuthorizationStatus::Granted : AuthorizationStatus::NotDetermined;
  }

  static void on_geoclue_updated(GDBusConnection*, const char*, const char*, const char*, const char*, GVariant* args, gpointer data) {
    auto self = static_cast<std::weak_ptr<State>*>(data)->lock(); if (!self) return;
    const char *old_path = nullptr, *new_path = nullptr; g_variant_get(args, "(&o&o)", &old_path, &new_path);
    if (!new_path || !*new_path) return;
    g_autoptr(GDBusConnection) bus = self->ref_bus(); if (!bus) return;
    g_autoptr(GDBusProxy) loc = g_dbus_proxy_new_sync(bus, G_DBUS_PROXY_FLAGS_NONE, nullptr, kGeoClue, new_path, kLocationIface, nullptr, nullptr);
    if (!loc) return;
    self->deliver_fix({read_double(loc, "Latitude", 0.0), read_double(loc, "Longitude", 0.0), read_double(loc, "Altitude", std::nan("")),
        read_double(loc, "Accuracy", -1.0), -1.0, read_double(loc, "Speed", -1.0), read_double(loc, "Heading", -1.0), static_cast<int64_t>(g_get_real_time() / 1000)});
  }

  void deliver_fix(const LocationFix& fix) {
    if (!valid_coords(fix.latitude, fix.longitude)) return;
    std::vector<PendingFix> oneshots; std::vector<uint32_t> watch_ids;
    std::vector<std::pair<std::string, GeofenceTransition>> fence_hits; bool should_stop = false;
    { std::lock_guard lock(mu); if (destroyed) return; oneshots.swap(pending_fixes);
      for (auto& [id, w] : watches) if (w.config.distanceFilterM <= 0.0 || !w.has_last || haversine_m(w.last_lat, w.last_lon, fix.latitude, fix.longitude) >= w.config.distanceFilterM)
        { w.has_last = true; w.last_lat = fix.latitude; w.last_lon = fix.longitude; watch_ids.push_back(id); }
      for (auto& [id, f] : fences) {
        const int in = haversine_m(fix.latitude, fix.longitude, f.region.latitude, f.region.longitude) <= f.region.radiusM ? 1 : 0;
        if (in == 1 && f.inside != 1 && f.region.notifyOnEntry) fence_hits.emplace_back(id, GeofenceTransition::Entered);
        else if (in == 0 && f.inside == 1 && f.region.notifyOnExit) fence_hits.emplace_back(id, GeofenceTransition::Exited);
        f.inside = in;
      }
      should_stop = watches.empty() && fences.empty() && pending_fixes.empty(); }
    cv.notify_all();
    for (auto& p : oneshots) if (!p.settled->exchange(true) && !cancels->finish_and_check_suppressed(p.id, p.flag)) p.done(NV_MOD_OK, fix);
    if (sink.emit_fn) { for (uint32_t id : watch_ids) hybrid::LocationHostRegistration::pushPosition(sink, {}, id, fix);
      for (const auto& [id, tr] : fence_hits) hybrid::LocationHostRegistration::pushGeofenceEvent(sink, {}, id, tr, fix); }
    if (should_stop) stop_geoclue();
  }

  static void set_prop(GDBusConnection* bus, const std::string& path, const char* name, GVariant* val) {
    g_autoptr(GVariant) r = g_dbus_connection_call_sync(bus, kGeoClue, path.c_str(), "org.freedesktop.DBus.Properties",
        "Set", g_variant_new("(ssv)", kClientIface, name, val), nullptr, G_DBUS_CALL_FLAGS_NONE, 2000, nullptr, nullptr); (void)r;
  }
  guint subscribe_on_worker(GDBusConnection* bus, const std::string& path) {
    if (!loop_ctx) return 0;
    auto req = std::make_shared<SubReq>(bus, path, shared_from_this());
    g_main_context_invoke_full(loop_ctx, G_PRIORITY_DEFAULT, +[](gpointer data) -> gboolean {
      auto& r = **static_cast<std::shared_ptr<SubReq>*>(data);
      if (auto self = r.self.lock()) { auto* weak = new std::weak_ptr<State>(self);
        r.id = g_dbus_connection_signal_subscribe(r.bus, kGeoClue, kClientIface, "LocationUpdated", r.path.c_str(), nullptr,
            G_DBUS_SIGNAL_FLAGS_NONE, on_geoclue_updated, weak, +[](gpointer p) { delete static_cast<std::weak_ptr<State>*>(p); }); }
      return G_SOURCE_REMOVE;
    }, new std::shared_ptr<SubReq>(req), +[](gpointer data) {
      auto* holder = static_cast<std::shared_ptr<SubReq>*>(data);
      { std::lock_guard lock((*holder)->mu); (*holder)->done = true; } (*holder)->cv.notify_all(); g_object_unref((*holder)->bus); delete holder;
    });
    std::unique_lock lock(req->mu); req->cv.wait(lock, [&] { return req->done; }); return req->id;
  }

  bool ensure_geoclue_started(Accuracy acc, double dist_m) {
    g_autoptr(GDBusConnection) bus = ref_bus(); if (!bus || !loop_ctx) return false;
    std::string path; { std::lock_guard lock(mu); path = client_path; }
    if (path.empty()) {
      g_autoptr(GVariant) res = g_dbus_connection_call_sync(bus, kGeoClue, kManagerPath, kManagerIface, "GetClient",
          nullptr, G_VARIANT_TYPE("(o)"), G_DBUS_CALL_FLAGS_NONE, 3000, nullptr, nullptr);
      const char* raw = nullptr; if (res) g_variant_get(res, "(&o)", &raw); if (!raw || !*raw) return false;
      path = raw; const char* app_id = desktop_id();
      set_prop(bus, path, "DesktopId", g_variant_new_string(app_id ? app_id : "org.nativeview.app"));
      const guint sub = subscribe_on_worker(bus, path); if (!sub) return false;
      std::lock_guard lock(mu);
      if (destroyed) { g_dbus_connection_signal_unsubscribe(bus, sub); return false; }
      if (client_path.empty()) { client_path = path; signal_sub = sub; } else { g_dbus_connection_signal_unsubscribe(bus, sub); path = client_path; }
    }
    set_prop(bus, path, "RequestedAccuracyLevel", g_variant_new_uint32(acc == Accuracy::Coarse ? 4u : acc == Accuracy::Balanced ? 6u : 8u));
    set_prop(bus, path, "DistanceThreshold", g_variant_new_uint32(static_cast<uint32_t>(dist_m > 0 ? dist_m : 0)));
    GError* err = nullptr;
    g_autoptr(GVariant) started = g_dbus_connection_call_sync(bus, kGeoClue, path.c_str(), kClientIface, "Start", nullptr, nullptr, G_DBUS_CALL_FLAGS_NONE, 3000, nullptr, &err);
    if (!started) {
      access_denied = err && (g_error_matches(err, G_DBUS_ERROR, G_DBUS_ERROR_ACCESS_DENIED) || (err->message && (g_strrstr(err->message, "Denied") || g_strrstr(err->message, "denied"))));
      g_clear_error(&err); return false;
    }
    started_ok = true; access_denied = false; return true;
  }

  void stop_geoclue() {
    g_autoptr(GDBusConnection) bus = nullptr; std::string path; guint sub = 0;
    { std::lock_guard lock(mu); if (client_path.empty() || !sys_bus) return;
      bus = G_DBUS_CONNECTION(g_object_ref(sys_bus)); path = std::move(client_path); sub = std::exchange(signal_sub, 0u); }
    if (sub) g_dbus_connection_signal_unsubscribe(bus, sub);
    g_autoptr(GVariant) r = g_dbus_connection_call_sync(bus, kGeoClue, path.c_str(), kClientIface, "Stop", nullptr, nullptr, G_DBUS_CALL_FLAGS_NONE, 2000, nullptr, nullptr); (void)r;
  }
};

class LinuxLocationHost final : public hybrid::LocationProvider {
  template <class T> using Done = std::function<void(int32_t, T)>;
  std::shared_ptr<State> state_;
  void stop_if_idle(bool idle) { if (idle) state_->stop_geoclue(); }
 public:
  explicit LinuxLocationHost(NvDirectEventSink sink) : state_(std::make_shared<State>(sink)) {}
  ~LinuxLocationHost() override {
    state_->cancels->mark_destroyed(); { std::lock_guard lock(state_->mu); state_->destroyed = true; state_->pending_fixes.clear(); }
    state_->cv.notify_all(); state_->stop_geoclue(); state_->stop_worker();
  }
  AuthorizationStatus authorizationStatus(NvSurfaceToken) override { return state_->current_auth(); }
  void requestAuthorization(NvSurfaceToken, uint64_t, bool, Done<AuthorizationStatus> done) override {
    auto status = state_->current_auth();
    if (status == AuthorizationStatus::NotDetermined) {
      const bool idle = [&] { std::lock_guard lock(state_->mu); return state_->watches.empty() && state_->fences.empty() && state_->pending_fixes.empty(); }();
      state_->ensure_geoclue_started(Accuracy::Balanced, 0.0); status = state_->current_auth(); if (idle) state_->stop_geoclue();
    }
    done(NV_MOD_OK, status);
  }
  void currentPosition(NvSurfaceToken, uint64_t id, Accuracy acc, uint32_t timeout_ms, Done<LocationFix> done) override {
    auto flag = state_->cancels->register_or_suppress(id); if (!flag) return;
    if (!state_->ensure_geoclue_started(acc, 0.0)) { if (!state_->cancels->finish_and_check_suppressed(id, flag)) done(state_->access_denied.load() ? NV_MOD_PERMISSION_DENIED : NV_MOD_UNSUPPORTED, {}); return; }
    if (flag->load()) { (void)state_->cancels->finish_and_check_suppressed(id, flag); return; }
    auto settled = std::make_shared<std::atomic<bool>>(false);
    { std::lock_guard lock(state_->mu); if (state_->destroyed || flag->load()) { (void)state_->cancels->finish_and_check_suppressed(id, flag); return; }
      state_->pending_fixes.push_back({id, settled, flag, std::move(done)}); }
    if (timeout_ms > 0) std::thread([st = state_, id, settled, flag, timeout_ms] {
      std::unique_lock lock(st->mu);
      st->cv.wait_for(lock, std::chrono::milliseconds(timeout_ms), [&] { return st->destroyed || settled->load(); });
      if (st->destroyed || settled->exchange(true)) return;
      Done<LocationFix> cb; for (auto it = st->pending_fixes.begin(); it != st->pending_fixes.end(); ++it) if (it->id == id) { cb = std::move(it->done); st->pending_fixes.erase(it); break; }
      const bool idle = st->watches.empty() && st->fences.empty() && st->pending_fixes.empty();
      lock.unlock(); if (cb && !st->cancels->finish_and_check_suppressed(id, flag)) cb(NV_MOD_CANCELLED, {}); if (idle) st->stop_geoclue();
    }).detach();
  }
  uint32_t startWatch(NvSurfaceToken, const WatchConfig& cfg) override {
    if (!std::isfinite(cfg.distanceFilterM) || cfg.distanceFilterM < 0.0) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "distanceFilterM");
    if (!state_->ensure_geoclue_started(cfg.accuracy, cfg.distanceFilterM)) throw hybrid::DirectError(state_->access_denied.load() ? NV_MOD_PERMISSION_DENIED : NV_MOD_UNSUPPORTED, "GeoClue2 unavailable");
    std::lock_guard lock(state_->mu); const uint32_t id = state_->next_watch++; if (state_->next_watch == 0) state_->next_watch = 1;
    state_->watches.emplace(id, WatchState{cfg, false, 0.0, 0.0}); return id;
  }
  void stopWatch(NvSurfaceToken, uint32_t watch_id) override {
    if (watch_id == 0) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "watch_id == 0");
    bool idle = false; { std::lock_guard lock(state_->mu); if (state_->watches.erase(watch_id) == 0) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "unknown watch");
      idle = state_->watches.empty() && state_->fences.empty() && state_->pending_fixes.empty(); } stop_if_idle(idle);
  }
  void addGeofence(NvSurfaceToken, const GeofenceRegion& reg) override {
    if (reg.id.empty() || !valid_coords(reg.latitude, reg.longitude) || !std::isfinite(reg.radiusM) || reg.radiusM < 1.0 || (!reg.notifyOnEntry && !reg.notifyOnExit))
      throw hybrid::DirectError(NV_MOD_INVALID_ARG, "geofence");
    if (!state_->ensure_geoclue_started(Accuracy::Balanced, 0.0)) throw hybrid::DirectError(state_->access_denied.load() ? NV_MOD_PERMISSION_DENIED : NV_MOD_UNSUPPORTED, "GeoClue2 unavailable");
    std::lock_guard lock(state_->mu); state_->fences[reg.id] = FenceState{reg, -1};
  }
  void removeGeofence(NvSurfaceToken, std::string_view id) override {
    if (id.empty()) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "empty id");
    bool idle = false; { std::lock_guard lock(state_->mu); if (state_->fences.erase(std::string(id)) == 0) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "unknown geofence");
      idle = state_->watches.empty() && state_->fences.empty() && state_->pending_fixes.empty(); } stop_if_idle(idle);
  }
  void reverseGeocode(NvSurfaceToken, uint64_t, double lat, double lon, Done<Placemark> done) override { done(valid_coords(lat, lon) ? NV_MOD_UNSUPPORTED : NV_MOD_INVALID_ARG, {}); }
  void cancel(NvSurfaceToken, uint64_t id) override {
    state_->cancels->cancel(id); bool idle = false;
    { std::lock_guard lock(state_->mu); for (auto& p : state_->pending_fixes) if (p.id == id) p.settled->store(true);
      std::erase_if(state_->pending_fixes, [id](const auto& e) { return e.id == id; });
      idle = state_->watches.empty() && state_->fences.empty() && state_->pending_fixes.empty(); }
    state_->cv.notify_all(); stop_if_idle(idle);
  }
};
}  // namespace

std::unique_ptr<hybrid::LocationProvider> make_linux_host(NvDirectEventSink sink) { return std::make_unique<LinuxLocationHost>(sink); }
}  // namespace nv::location
#else
namespace nv::location {
std::unique_ptr<hybrid::LocationProvider> make_linux_host(NvDirectEventSink) { return std::make_unique<UnsupportedProvider>(); }
}  // namespace nv::location
#endif
