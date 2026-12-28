#include <nv/sensors/SensorsHybridSpec.generated.hpp>

int main() {
  // #region stream
  nv::hybrid::SensorsClient sensors;
  if (auto avail = sensors.availability(nv::hybrid::SensorKind::Attitude);
      avail.has_value() && *avail == nv::hybrid::SensorAvailability::Available) {
    if (auto sub = sensors.subscribe(nv::hybrid::SensorKind::Attitude, 20); sub.has_value()) {
      (void)sensors.unsubscribe(*sub);
    }
  }
  // #endregion stream
  return 0;
}
