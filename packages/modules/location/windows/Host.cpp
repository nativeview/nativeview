#include <nv/location/provider.hpp>
#include <nv/host/cancel_tracker.hpp>
#if defined(_WIN32)
#include <windows.h>
#if __has_include(<winrt/Windows.Devices.Geolocation.h>)
#include <winrt/Windows.Devices.Geolocation.h>
#include <winrt/Windows.Foundation.h>
#if __has_include(<winrt/Windows.Security.Authorization.AppCapabilityAccess.h>)
#include <winrt/Windows.Security.Authorization.AppCapabilityAccess.h>
#define NV_HAS_WINRT_CAP 1
#endif
#include <chrono>
#include <cmath>
#include <map>
#include <mutex>
#include <vector>
#define NV_HAS_WINRT_GEOLOCATION 1
#endif

namespace nv::location {
using hybrid::Accuracy;
using hybrid::AuthorizationStatus;
using hybrid::GeofenceRegion;
using hybrid::GeofenceTransition;
using hybrid::LocationFix;
using hybrid::Placemark;
using hybrid::WatchConfig;

#if NV_HAS_WINRT_GEOLOCATION
namespace geo = winrt::Windows::Devices::Geolocation;

static void ensure_winrt_apartment() {
  try { winrt::init_apartment(winrt::apartment_type::multi_threaded); }
  catch (const winrt::hresult_error& e) { if (e.code() != RPC_E_CHANGED_MODE) throw; }
}

static AuthorizationStatus translate_access(geo::GeolocationAccessStatus status) {
  switch (status) {
    case geo::GeolocationAccessStatus::Allowed: return AuthorizationStatus::Granted;
    case geo::GeolocationAccessStatus::Denied: return AuthorizationStatus::PermanentlyDenied;
    default: return AuthorizationStatus::NotDetermined;
  }
}

static LocationFix to_fix(geo::Geoposition const& pos) {
  auto c = pos.Coordinate();
  auto pt = c.Point().Position();
  const auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(c.Timestamp().time_since_epoch()).count();
  return LocationFix{
      pt.Latitude, pt.Longitude, pt.Altitude, c.Accuracy(),
      c.AltitudeAccuracy() ? c.AltitudeAccuracy().Value() : -1.0,
      c.Speed() ? c.Speed().Value() : -1.0, c.Heading() ? c.Heading().Value() : -1.0,
      ms - 11644473600000LL};
}

struct Watch { WatchConfig cfg; bool has_last = false; double lat = 0; double lon = 0; };
struct Fence { GeofenceRegion reg; int inside = -1; };

struct State : std::enable_shared_from_this<State> {
  NvDirectEventSink sink;
  std::shared_ptr<host::CancelTracker> cancels = std::make_shared<host::CancelTracker>();
  std::mutex mu;
  uint32_t next_watch = 1;
  bool destroyed = false;
  AuthorizationStatus cached_status = AuthorizationStatus::NotDetermined;
  std::map<uint32_t, Watch> watches;
  std::map<std::string, Fence> fences;
  std::map<uint64_t, winrt::Windows::Foundation::IAsyncInfo> active_ops;
  explicit State(NvDirectEventSink s) : sink(s) {}
};

class WindowsLocationHost final : public hybrid::LocationProvider {
  std::shared_ptr<State> state_;
  std::mutex winrt_mu_;
  geo::Geolocator locator_{nullptr};
  geo::Geolocator::PositionChanged_revoker revoker_;

  void sync_locator() {
    bool active = false; double min_dist = 0.0; uint32_t min_ms = 0; Accuracy best = Accuracy::Coarse;
    {
      std::lock_guard lock(state_->mu);
      active = !state_->destroyed && (!state_->watches.empty() || !state_->fences.empty());
      for (const auto& [_, w] : state_->watches) {
        if (w.cfg.accuracy > best) best = w.cfg.accuracy;
        if (w.cfg.distanceFilterM > 0 && (min_dist == 0.0 || w.cfg.distanceFilterM < min_dist)) min_dist = w.cfg.distanceFilterM;
        if (w.cfg.minIntervalMs > 0 && (min_ms == 0 || w.cfg.minIntervalMs < min_ms)) min_ms = w.cfg.minIntervalMs;
      }
      if (!state_->fences.empty() && best < Accuracy::Balanced) best = Accuracy::Balanced;
    }
    std::lock_guard wlock(winrt_mu_);
    if (!active) { revoker_.revoke(); return; }
    ensure_winrt_apartment();
    if (!locator_) locator_ = geo::Geolocator();
    locator_.DesiredAccuracy(best >= Accuracy::High ? geo::PositionAccuracy::High : geo::PositionAccuracy::Default);
    locator_.MovementThreshold(min_dist);
    locator_.ReportInterval(min_ms);
    if (!revoker_) {
      std::weak_ptr<State> weak = state_;
      revoker_ = locator_.PositionChanged(winrt::auto_revoke, [weak](auto const&, geo::PositionChangedEventArgs const& args) {
        auto st = weak.lock(); if (!st) return;
        const auto fix = to_fix(args.Position());
        std::vector<uint32_t> hit_watches;
        std::vector<std::pair<std::string, GeofenceTransition>> hit_fences;
        {
          std::lock_guard lock(st->mu);
          if (st->destroyed) return;
          for (auto& [id, w] : st->watches) {
            if (w.cfg.distanceFilterM <= 0.0 || !w.has_last || haversine_m(w.lat, w.lon, fix.latitude, fix.longitude) >= w.cfg.distanceFilterM) {
              w.has_last = true; w.lat = fix.latitude; w.lon = fix.longitude; hit_watches.push_back(id);
            }
          }
          for (auto& [id, f] : st->fences) {
            const int in = haversine_m(fix.latitude, fix.longitude, f.reg.latitude, f.reg.longitude) <= f.reg.radiusM ? 1 : 0;
            if (in == 1 && f.inside != 1 && f.reg.notifyOnEntry) hit_fences.emplace_back(id, GeofenceTransition::Entered);
            else if (in == 0 && f.inside == 1 && f.reg.notifyOnExit) hit_fences.emplace_back(id, GeofenceTransition::Exited);
            f.inside = in;
          }
        }
        if (st->sink.emit_fn) {
          for (uint32_t id : hit_watches) hybrid::LocationHostRegistration::pushPosition(st->sink, {}, id, fix);
          for (const auto& [id, tr] : hit_fences) hybrid::LocationHostRegistration::pushGeofenceEvent(st->sink, {}, id, tr, fix);
        }
      });
    }
  }

 public:
  explicit WindowsLocationHost(NvDirectEventSink sink) : state_(std::make_shared<State>(sink)) {}
  ~WindowsLocationHost() override {
    state_->cancels->mark_destroyed();
    std::vector<winrt::Windows::Foundation::IAsyncInfo> ops;
    { std::lock_guard lock(state_->mu); state_->destroyed = true; for (auto& [_, op] : state_->active_ops) ops.push_back(op); state_->active_ops.clear(); }
    for (auto& op : ops) { try { op.Cancel(); } catch (...) {} }
    std::lock_guard wlock(winrt_mu_);
    revoker_.revoke();
  }

  AuthorizationStatus authorizationStatus(NvSurfaceToken) override {
#if NV_HAS_WINRT_CAP
    try {
      ensure_winrt_apartment();
      using namespace winrt::Windows::Security::Authorization::AppCapabilityAccess;
      const auto acc = AppCapability::Create(L"location").CheckAccess();
      const auto cur = acc == AppCapabilityAccessStatus::Allowed ? AuthorizationStatus::Granted
                     : acc == AppCapabilityAccessStatus::DeniedByUser ? AuthorizationStatus::PermanentlyDenied
                     : acc == AppCapabilityAccessStatus::UserPromptRequired ? AuthorizationStatus::NotDetermined
                     : AuthorizationStatus::Restricted;
      std::lock_guard lock(state_->mu);
      state_->cached_status = cur;
      return cur;
    } catch (const winrt::hresult_error&) {}
#endif
    std::lock_guard lock(state_->mu);
    return state_->cached_status;
  }

  void requestAuthorization(NvSurfaceToken, uint64_t id, bool, Done<AuthorizationStatus> done) override {
    auto flag = state_->cancels->register_or_suppress(id); if (!flag) return;
    try {
      ensure_winrt_apartment();
      auto op = geo::Geolocator::RequestAccessAsync();
      { std::lock_guard lock(state_->mu); state_->active_ops.emplace(id, op); }
      std::weak_ptr<State> weak = state_;
      op.Completed([weak, id, flag, done](auto const& task, auto status) {
        auto st = weak.lock(); if (!st) return;
        const auto result = status == winrt::Windows::Foundation::AsyncStatus::Completed ? translate_access(task.GetResults()) : AuthorizationStatus::Unsupported;
        bool changed = false;
        { std::lock_guard lock(st->mu); st->active_ops.erase(id); if (st->cached_status != result) { st->cached_status = result; changed = true; } }
        if (changed && st->sink.emit_fn) hybrid::LocationHostRegistration::pushAuthorizationChanged(st->sink, {}, result);
        if (!st->cancels->finish_and_check_suppressed(id, flag)) done(NV_MOD_OK, result);
      });
    } catch (const winrt::hresult_error&) {
      if (!state_->cancels->finish_and_check_suppressed(id, flag)) done(NV_MOD_OK, AuthorizationStatus::Unsupported);
    }
  }

  void currentPosition(NvSurfaceToken, uint64_t id, Accuracy acc, uint32_t timeout_ms, Done<LocationFix> done) override {
    auto flag = state_->cancels->register_or_suppress(id); if (!flag) return;
    try {
      ensure_winrt_apartment();
      geo::Geolocator loc;
      loc.DesiredAccuracy(acc >= Accuracy::High ? geo::PositionAccuracy::High : geo::PositionAccuracy::Default);
      auto op = timeout_ms > 0 ? loc.GetGeopositionAsync(std::chrono::seconds(0), std::chrono::milliseconds(timeout_ms)) : loc.GetGeopositionAsync();
      { std::lock_guard lock(state_->mu); state_->active_ops.emplace(id, op); }
      std::weak_ptr<State> weak = state_;
      op.Completed([weak, id, flag, done](auto const& task, auto status) {
        auto st = weak.lock(); if (!st) return;
        { std::lock_guard lock(st->mu); st->active_ops.erase(id); }
        if (st->cancels->finish_and_check_suppressed(id, flag)) return;
        if (status == winrt::Windows::Foundation::AsyncStatus::Canceled) { done(NV_MOD_CANCELLED, {}); return; }
        if (status != winrt::Windows::Foundation::AsyncStatus::Completed) { done(NV_MOD_IO_ERROR, {}); return; }
        done(NV_MOD_OK, to_fix(task.GetResults()));
      });
    } catch (const winrt::hresult_error&) {
      if (!state_->cancels->finish_and_check_suppressed(id, flag)) done(NV_MOD_UNSUPPORTED, {});
    }
  }

  uint32_t startWatch(NvSurfaceToken, const WatchConfig& cfg) override {
    if (!std::isfinite(cfg.distanceFilterM) || cfg.distanceFilterM < 0.0) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "distanceFilterM");
    uint32_t id = 0;
    { std::lock_guard lock(state_->mu); id = state_->next_watch++; if (state_->next_watch == 0) state_->next_watch = 1; state_->watches.emplace(id, Watch{cfg, false, 0, 0}); }
    sync_locator();
    return id;
  }

  void stopWatch(NvSurfaceToken, uint32_t watch_id) override {
    if (watch_id == 0) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "watch_id == 0");
    { std::lock_guard lock(state_->mu); if (state_->watches.erase(watch_id) == 0) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "unknown watch"); }
    sync_locator();
  }

  void addGeofence(NvSurfaceToken, const GeofenceRegion& reg) override {
    if (reg.id.empty() || !valid_coords(reg.latitude, reg.longitude) || !std::isfinite(reg.radiusM) || reg.radiusM < 1.0 || (!reg.notifyOnEntry && !reg.notifyOnExit))
      throw hybrid::DirectError(NV_MOD_INVALID_ARG, "invalid geofence");
    { std::lock_guard lock(state_->mu); state_->fences[reg.id] = Fence{reg, -1}; }
    sync_locator();
  }

  void removeGeofence(NvSurfaceToken, std::string_view id) override {
    if (id.empty()) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "empty id");
    { std::lock_guard lock(state_->mu); if (state_->fences.erase(std::string(id)) == 0) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "unknown geofence"); }
    sync_locator();
  }

  void reverseGeocode(NvSurfaceToken, uint64_t, double lat, double lon, Done<Placemark> done) override {
    done(valid_coords(lat, lon) ? NV_MOD_UNSUPPORTED : NV_MOD_INVALID_ARG, {});
  }

  void cancel(NvSurfaceToken, uint64_t id) override {
    state_->cancels->cancel(id);
    winrt::Windows::Foundation::IAsyncInfo op{nullptr};
    { std::lock_guard lock(state_->mu); if (auto it = state_->active_ops.find(id); it != state_->active_ops.end()) { op = it->second; state_->active_ops.erase(it); } }
    if (op) { try { op.Cancel(); } catch (...) {} }
  }
};
#endif

std::unique_ptr<hybrid::LocationProvider> make_windows_host(NvDirectEventSink sink) {
#if NV_HAS_WINRT_GEOLOCATION
  return std::make_unique<WindowsLocationHost>(sink);
#else
  (void)sink; return std::make_unique<UnsupportedProvider>();
#endif
}
}  // namespace nv::location
#endif
