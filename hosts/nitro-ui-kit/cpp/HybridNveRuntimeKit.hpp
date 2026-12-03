#pragma once
#include <NveHost/HybridNveRuntimeKitSpec.hpp>
#include <string>
#ifdef __APPLE__
extern "C" const void* nve_nitro_ui_kit_runtime_anchor(void);
#endif
namespace margelo::nitro::nve::kit {
class HybridNveRuntimeKit final : public HybridNveRuntimeKitSpec {
public:
  static std::string getKitVersion() {
#ifdef __APPLE__
    (void)nve_nitro_ui_kit_runtime_anchor();
#endif
    return "0.1.0";
  }
};
}
