#import "NveMacOsModules.h"

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace nve::macos {

DirectOsModules::DirectOsModules(std::optional<std::string> clipboard_pasteboard,
                                 bool apply_menu_to_nsapp)
    : clipboard_(std::move(clipboard_pasteboard)),
      desktop_menu_(NveDirectEventSink{nullptr, nullptr}, apply_menu_to_nsapp),
      clipboard_reg_(clipboard_),
      filesystem_reg_(filesystem_),
      secure_store_reg_(secure_store_),
      linking_reg_(linking_),
      system_env_reg_(system_env_),
      haptics_reg_(haptics_),
      desktop_menu_reg_(desktop_menu_) {}

DirectOsModules::~DirectOsModules() {
  unregisterAll();
}

bool DirectOsModules::registerAll(const NveRuntimeApi *api) noexcept {
  try {
    if (api == nullptr || api->register_host_ops == nullptr || api->unregister_host_ops == nullptr) {
      return false;
    }
    const auto reg = api->register_host_ops;
    const auto unreg = api->unregister_host_ops;
    const auto wire = &nve_runtime_register_wire_bridge;
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    desktop_menu_.set_event_sink(sink);
    const bool ok =
        clipboard_reg_.register_with(reg, unreg, wire) >= 0 &&
        filesystem_reg_.register_with(reg, unreg, wire) >= 0 &&
        secure_store_reg_.register_with(reg, unreg, wire) >= 0 &&
        linking_reg_.register_with(reg, unreg, wire) >= 0 &&
        system_env_reg_.register_with(reg, unreg, wire) >= 0 &&
        haptics_reg_.register_with(reg, unreg, wire) >= 0 &&
        desktop_menu_reg_.register_with(reg, unreg, wire) >= 0;
    if (!ok) {
      unregisterAll();
      return false;
    }
    linking_.setEventSink(sink);
    system_env_.startObserving(sink);
    return true;
  } catch (...) {
    unregisterAll();
    return false;
  }
}

void DirectOsModules::unregisterAll() noexcept {
  try {
    linking_.setEventSink(NveDirectEventSink{nullptr, nullptr});
    system_env_.stopObserving();
    desktop_menu_.set_event_sink(NveDirectEventSink{nullptr, nullptr});
    desktop_menu_reg_.unregister();
    haptics_reg_.unregister();
    system_env_reg_.unregister();
    linking_reg_.unregister();
    secure_store_reg_.unregister();
    filesystem_reg_.unregister();
    clipboard_reg_.unregister();
  } catch (...) {
  }
}

}  // namespace nve::macos
