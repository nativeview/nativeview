#include <nv/haptics/HapticsHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

class ExampleHapticsProvider final : public nv::hybrid::HapticsProvider {
 public:
  std::vector<std::string> log;

  void impact(NvSurfaceToken, nv::hybrid::ImpactStyle style) override {
    log.push_back("impact:" + std::to_string(static_cast<uint8_t>(style)));
  }
  void notification(NvSurfaceToken, nv::hybrid::NotificationHaptic kind) override {
    log.push_back("notification:" + std::to_string(static_cast<uint8_t>(kind)));
  }
  void selection(NvSurfaceToken) override { log.push_back("selection"); }
  void interaction(NvSurfaceToken, nv::hybrid::InteractionHaptic kind) override {
    log.push_back("interaction:" + std::to_string(static_cast<uint8_t>(kind)));
  }
  void prepare(NvSurfaceToken, nv::hybrid::HapticStyle style) override {
    log.push_back("prepare:" + std::to_string(static_cast<uint8_t>(style)));
  }
};

}  // namespace

int main() {
  auto provider = std::make_shared<ExampleHapticsProvider>();
  nv::host::ServiceRegistry::register_provider(nv::hybrid::HapticsClient::kServiceId, provider);

  // #region quickstart
  nv::hybrid::HapticsClient haptics;

  auto prepared = haptics.prepare(nv::hybrid::HapticStyle::ImpactMedium);
  auto impacted = haptics.impact(nv::hybrid::ImpactStyle::Medium);
  auto notified = haptics.notification(nv::hybrid::NotificationHaptic::Success);
  auto ticked = haptics.selection();
  auto toggled = haptics.interaction(nv::hybrid::InteractionHaptic::ToggleOn);
  // #endregion quickstart

  assert(prepared.has_value());
  assert(impacted.has_value());
  assert(notified.has_value());
  assert(ticked.has_value());
  assert(toggled.has_value());
  assert(provider->log.size() == 5u);
  std::cout << "C++ HapticsClient example passed (" << provider->log.size() << " events)\n";
  return 0;
}
