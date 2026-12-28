#include <nv/sensors/provider.hpp>

// Linux `iio-sensor-proxy` exposes only discrete screen-orientation labels (normal/bottom-up/
// left-up/right-up), never raw 3-axis accelerometer, gyroscope, magnetometer, quaternion, or
// pedometer streams. Report `Unsupported` honestly instead of fabricating synthetic IMU samples.
namespace nv::sensors {
std::unique_ptr<hybrid::SensorsProvider> make_linux_host(NvDirectEventSink) {
  return std::make_unique<UnsupportedProvider>();
}
}  // namespace nv::sensors
