#include <nv/location/LocationHybridSpec.generated.hpp>

int main() {
  // #region watch
  nv::hybrid::LocationClient location;
  if (auto status = location.authorization_status();
      status.has_value() && *status == nv::hybrid::AuthorizationStatus::Granted) {
    nv::hybrid::WatchConfig cfg{};
    cfg.distanceFilterM = 25.0;
    cfg.minIntervalMs = 1000;
    cfg.timeoutMs = 10000;
    cfg.accuracy = nv::hybrid::Accuracy::Balanced;
    if (auto watch = location.start_watch(cfg); watch.has_value()) {
      (void)location.stop_watch(*watch);
    }
  }
  // #endregion watch
  return 0;
}
