#pragma once
#include <NativeViewHost/HybridNvRuntimeKitSpec.hpp>
#include <string>
#ifdef __APPLE__
extern "C" const void* nv_nitro_ui_kit_runtime_anchor(void);
#endif
namespace margelo::nitro::nv::kit {
class HybridNvRuntimeKit final : public HybridNvRuntimeKitSpec {
public:
  static std::string getKitVersion() {
#ifdef __APPLE__
    (void)nv_nitro_ui_kit_runtime_anchor();
#endif
    return "0.1.0-rc.1";
  }
};
}
