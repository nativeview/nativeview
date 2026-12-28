#pragma once

#include <nv/sensors/SensorsHybridSpec.generated.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <cstdint>
#include <functional>
#include <memory>

namespace nv::sensors {
inline uint32_t normalize_interval(uint32_t ms) {
  if (ms == 0) return 20u;
  if (ms > 60000u) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "interval_ms out of range");
  return ms;
}

class UnsupportedProvider : public hybrid::SensorsProvider {
 public:
  using DoneAvail = std::function<void(int32_t, hybrid::SensorAvailability)>;
  hybrid::SensorCapabilities capabilities(NvSurfaceToken) override { return {}; }
  hybrid::SensorAvailability availability(NvSurfaceToken, hybrid::SensorKind) override {
    return hybrid::SensorAvailability::Unsupported;
  }
  void requestPermission(NvSurfaceToken, uint64_t, hybrid::SensorKind, DoneAvail done) override {
    done(NV_MOD_OK, hybrid::SensorAvailability::Unsupported);
  }
  uint32_t subscribe(NvSurfaceToken, hybrid::SensorKind, uint32_t) override {
    throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "sensor hardware unavailable");
  }
  void setInterval(NvSurfaceToken, uint32_t, uint32_t) override {
    throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "sensor hardware unavailable");
  }
  void unsubscribe(NvSurfaceToken, uint32_t) override {
    throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "sensor hardware unavailable");
  }
};

std::unique_ptr<hybrid::SensorsProvider> make_linux_host(NvDirectEventSink sink = {});
std::unique_ptr<hybrid::SensorsProvider> make_windows_host(NvDirectEventSink sink = {});
}  // namespace nv::sensors
