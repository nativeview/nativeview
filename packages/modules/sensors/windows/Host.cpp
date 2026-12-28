#include <nv/sensors/provider.hpp>
#if defined(_WIN32)
#include <windows.h>
#if __has_include(<winrt/Windows.Devices.Sensors.h>)
#include <winrt/Windows.Devices.Sensors.h>
#include <winrt/Windows.Foundation.h>
#include <algorithm>
#include <chrono>
#include <map>
#include <mutex>
#include <vector>
#define NV_HAS_WINRT_SENSORS 1
#endif

namespace nv::sensors {
using hybrid::AttitudeSample;
using hybrid::SensorAvailability;
using hybrid::SensorCapabilities;
using hybrid::SensorKind;
using hybrid::Vec3Sample;

#if NV_HAS_WINRT_SENSORS
namespace ds = winrt::Windows::Devices::Sensors;
constexpr double kG = 9.80665;
constexpr double kDegToRad = 0.017453292519943295;
// Offset between Windows FILETIME epoch (1601-01-01) and Unix epoch (1970-01-01) in nanoseconds.
constexpr int64_t kFileTimeToUnixNs = 11644473600000000000LL;

static void ensure_winrt_apartment() {
  try { winrt::init_apartment(winrt::apartment_type::multi_threaded); }
  catch (const winrt::hresult_error& e) { if (e.code() != RPC_E_CHANGED_MODE) throw; }
}

static int64_t unix_ts_ns(winrt::Windows::Foundation::DateTime dt) {
  return std::chrono::duration_cast<std::chrono::nanoseconds>(dt.time_since_epoch()).count() - kFileTimeToUnixNs;
}

struct State {
  NvDirectEventSink sink;
  std::mutex mu;
  uint32_t next_id = 1;
  bool destroyed = false;
  std::map<uint32_t, std::pair<SensorKind, uint32_t>> subs;
  explicit State(NvDirectEventSink s) : sink(s) {}

  std::vector<uint32_t> ids_for(SensorKind kind) {
    std::lock_guard lock(mu);
    std::vector<uint32_t> out;
    if (destroyed) return out;
    for (const auto& [id, p] : subs) if (p.first == kind) out.push_back(id);
    return out;
  }
};

class WindowsSensorsHost final : public hybrid::SensorsProvider {
  std::shared_ptr<State> state_;
  std::mutex winrt_mu_;
  ds::Accelerometer accel_{nullptr};
  ds::Gyrometer gyro_{nullptr};
  ds::Magnetometer mag_{nullptr};
  ds::OrientationSensor orient_{nullptr};
  ds::Accelerometer::ReadingChanged_revoker accel_rev_;
  ds::Gyrometer::ReadingChanged_revoker gyro_rev_;
  ds::Magnetometer::ReadingChanged_revoker mag_rev_;
  ds::OrientationSensor::ReadingChanged_revoker orient_rev_;

  void sync_kind(SensorKind kind) {
    uint32_t min_ms = 0;
    {
      std::lock_guard lock(state_->mu);
      if (!state_->destroyed) {
        for (const auto& [_, p] : state_->subs) {
          if (p.first == kind && (min_ms == 0 || p.second < min_ms)) min_ms = p.second;
        }
      }
    }
    std::lock_guard wlock(winrt_mu_);
    std::weak_ptr<State> weak = state_;
    if (kind == SensorKind::Accelerometer && accel_) {
      if (!min_ms) { accel_rev_.revoke(); return; }
      accel_.ReportInterval(std::max(min_ms, accel_.MinimumReportInterval()));
      if (!accel_rev_) accel_rev_ = accel_.ReadingChanged(winrt::auto_revoke, [weak](auto const&, ds::AccelerometerReadingChangedEventArgs const& e) {
        auto st = weak.lock(); if (!st || !st->sink.emit_fn) return;
        auto r = e.Reading();
        Vec3Sample s{r.AccelerationX() * kG, r.AccelerationY() * kG, r.AccelerationZ() * kG, unix_ts_ns(r.Timestamp())};
        for (uint32_t id : st->ids_for(SensorKind::Accelerometer))
          hybrid::SensorsHostRegistration::pushVec3(st->sink, {}, id, SensorKind::Accelerometer, s);
      });
    } else if (kind == SensorKind::Gyroscope && gyro_) {
      if (!min_ms) { gyro_rev_.revoke(); return; }
      gyro_.ReportInterval(std::max(min_ms, gyro_.MinimumReportInterval()));
      if (!gyro_rev_) gyro_rev_ = gyro_.ReadingChanged(winrt::auto_revoke, [weak](auto const&, ds::GyrometerReadingChangedEventArgs const& e) {
        auto st = weak.lock(); if (!st || !st->sink.emit_fn) return;
        auto r = e.Reading();
        Vec3Sample s{r.AngularVelocityX() * kDegToRad, r.AngularVelocityY() * kDegToRad, r.AngularVelocityZ() * kDegToRad, unix_ts_ns(r.Timestamp())};
        for (uint32_t id : st->ids_for(SensorKind::Gyroscope))
          hybrid::SensorsHostRegistration::pushVec3(st->sink, {}, id, SensorKind::Gyroscope, s);
      });
    } else if (kind == SensorKind::Magnetometer && mag_) {
      if (!min_ms) { mag_rev_.revoke(); return; }
      mag_.ReportInterval(std::max(min_ms, mag_.MinimumReportInterval()));
      if (!mag_rev_) mag_rev_ = mag_.ReadingChanged(winrt::auto_revoke, [weak](auto const&, ds::MagnetometerReadingChangedEventArgs const& e) {
        auto st = weak.lock(); if (!st || !st->sink.emit_fn) return;
        auto r = e.Reading();
        Vec3Sample s{r.MagneticFieldX(), r.MagneticFieldY(), r.MagneticFieldZ(), unix_ts_ns(r.Timestamp())};
        for (uint32_t id : st->ids_for(SensorKind::Magnetometer))
          hybrid::SensorsHostRegistration::pushVec3(st->sink, {}, id, SensorKind::Magnetometer, s);
      });
    } else if (kind == SensorKind::Attitude && orient_) {
      if (!min_ms) { orient_rev_.revoke(); return; }
      orient_.ReportInterval(std::max(min_ms, orient_.MinimumReportInterval()));
      if (!orient_rev_) orient_rev_ = orient_.ReadingChanged(winrt::auto_revoke, [weak](auto const&, ds::OrientationSensorReadingChangedEventArgs const& e) {
        auto st = weak.lock(); if (!st || !st->sink.emit_fn) return;
        auto r = e.Reading(); auto q = r.Quaternion();
        AttitudeSample s{q.X(), q.Y(), q.Z(), q.W(), unix_ts_ns(r.Timestamp())};
        for (uint32_t id : st->ids_for(SensorKind::Attitude))
          hybrid::SensorsHostRegistration::pushAttitude(st->sink, {}, id, s);
      });
    }
  }

 public:
  explicit WindowsSensorsHost(NvDirectEventSink sink) : state_(std::make_shared<State>(sink)) {
    try {
      ensure_winrt_apartment();
      accel_ = ds::Accelerometer::GetDefault();
      gyro_ = ds::Gyrometer::GetDefault();
      mag_ = ds::Magnetometer::GetDefault();
      orient_ = ds::OrientationSensor::GetDefault();
    } catch (const winrt::hresult_error&) {}
  }
  ~WindowsSensorsHost() override {
    { std::lock_guard lock(state_->mu); state_->destroyed = true; state_->subs.clear(); }
    std::lock_guard wlock(winrt_mu_);
    accel_rev_.revoke(); gyro_rev_.revoke(); mag_rev_.revoke(); orient_rev_.revoke();
  }

  SensorCapabilities capabilities(NvSurfaceToken) override {
    std::lock_guard wlock(winrt_mu_);
    SensorCapabilities c{};
    c.accelerometer = accel_ != nullptr; c.gyroscope = gyro_ != nullptr;
    c.magnetometer = mag_ != nullptr; c.attitude = orient_ != nullptr; c.pedometer = false;
    return c;
  }

  SensorAvailability availability(NvSurfaceToken token, SensorKind kind) override {
    const auto c = capabilities(token);
    const bool ok = (kind == SensorKind::Accelerometer && c.accelerometer) ||
                    (kind == SensorKind::Gyroscope && c.gyroscope) ||
                    (kind == SensorKind::Magnetometer && c.magnetometer) ||
                    (kind == SensorKind::Attitude && c.attitude);
    return ok ? SensorAvailability::Available : SensorAvailability::Unsupported;
  }

  void requestPermission(NvSurfaceToken token, uint64_t, SensorKind kind,
                         std::function<void(int32_t, SensorAvailability)> done) override {
    done(NV_MOD_OK, availability(token, kind));
  }

  uint32_t subscribe(NvSurfaceToken token, SensorKind kind, uint32_t interval_ms) override {
    const uint32_t norm = normalize_interval(interval_ms);
    if (availability(token, kind) != SensorAvailability::Available)
      throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "sensor unavailable");
    uint32_t id = 0;
    { std::lock_guard lock(state_->mu); id = state_->next_id++; if (state_->next_id == 0) state_->next_id = 1; state_->subs[id] = {kind, norm}; }
    sync_kind(kind);
    return id;
  }

  void setInterval(NvSurfaceToken, uint32_t sub_id, uint32_t interval_ms) override {
    if (sub_id == 0) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "subscription_id == 0");
    const uint32_t norm = normalize_interval(interval_ms);
    SensorKind kind{};
    {
      std::lock_guard lock(state_->mu);
      auto it = state_->subs.find(sub_id);
      if (it == state_->subs.end()) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "unknown subscription");
      it->second.second = norm; kind = it->second.first;
    }
    sync_kind(kind);
  }

  void unsubscribe(NvSurfaceToken, uint32_t sub_id) override {
    if (sub_id == 0) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "subscription_id == 0");
    SensorKind kind{};
    {
      std::lock_guard lock(state_->mu);
      auto it = state_->subs.find(sub_id);
      if (it == state_->subs.end()) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "unknown subscription");
      kind = it->second.first; state_->subs.erase(it);
    }
    sync_kind(kind);
  }
};
#endif

std::unique_ptr<hybrid::SensorsProvider> make_windows_host(NvDirectEventSink sink) {
#if NV_HAS_WINRT_SENSORS
  return std::make_unique<WindowsSensorsHost>(sink);
#else
  (void)sink; return std::make_unique<UnsupportedProvider>();
#endif
}
}  // namespace nv::sensors
#endif
