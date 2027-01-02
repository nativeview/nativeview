#pragma once

#include <nv/location/LocationHybridSpec.generated.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <cmath>
#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>

namespace nv::location {
inline bool valid_coords(double lat, double lon) {
  return std::isfinite(lat) && std::isfinite(lon) && lat >= -90.0 && lat <= 90.0 &&
         lon >= -180.0 && lon <= 180.0;
}

inline double haversine_m(double lat1, double lon1, double lat2, double lon2) {
  constexpr double kRad = 0.017453292519943295;
  const double dlat = (lat2 - lat1) * kRad * 0.5;
  const double dlon = (lon2 - lon1) * kRad * 0.5;
  const double a = std::sin(dlat) * std::sin(dlat) +
                   std::cos(lat1 * kRad) * std::cos(lat2 * kRad) * std::sin(dlon) * std::sin(dlon);
  return 2.0 * 6371008.8 * std::asin(std::sqrt(a < 0.0 ? 0.0 : (a > 1.0 ? 1.0 : a)));
}

class UnsupportedLocation : public hybrid::LocationProvider {
 public:
  template <class T> using Done = std::function<void(int32_t, T)>;
  hybrid::AuthorizationStatus authorizationStatus(NvSurfaceToken) override {
    return hybrid::AuthorizationStatus::Unsupported;
  }
  void requestAuthorization(NvSurfaceToken, uint64_t, bool, Done<hybrid::AuthorizationStatus> done) override {
    done(NV_MOD_OK, hybrid::AuthorizationStatus::Unsupported);
  }
  void currentPosition(NvSurfaceToken, uint64_t, hybrid::Accuracy, uint32_t, Done<hybrid::LocationFix> done) override {
    done(NV_MOD_UNSUPPORTED, {});
  }
  uint32_t startWatch(NvSurfaceToken, const hybrid::WatchConfig&) override {
    throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "location unsupported");
  }
  void stopWatch(NvSurfaceToken, uint32_t) override {
    throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "location unsupported");
  }
  void addGeofence(NvSurfaceToken, const hybrid::GeofenceRegion&) override {
    throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "geofencing unsupported");
  }
  void removeGeofence(NvSurfaceToken, std::string_view) override {
    throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "geofencing unsupported");
  }
  void reverseGeocode(NvSurfaceToken, uint64_t, double, double, Done<hybrid::Placemark> done) override {
    done(NV_MOD_UNSUPPORTED, {});
  }
};

std::unique_ptr<hybrid::LocationProvider> make_linux_host(NvDirectEventSink sink = {});
std::unique_ptr<hybrid::LocationProvider> make_windows_host(NvDirectEventSink sink = {});
}  // namespace nv::location
