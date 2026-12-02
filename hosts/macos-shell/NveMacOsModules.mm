#import "NveMacOsModules.h"

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace nve::macos {

DirectOsModules::DirectOsModules(std::optional<std::string> clipboard_pasteboard,
                                 bool apply_menu_to_nsapp)
    : clipboard_(std::move(clipboard_pasteboard)),
      desktop_menu_(NveDirectEventSink{nullptr, nullptr}, apply_menu_to_nsapp) {}

DirectOsModules::~DirectOsModules() { unregisterAll(); }

bool DirectOsModules::registerAll(const NveRuntimeApi *api) noexcept {
  try {
    if (!api || !api->register_host_ops || !api->unregister_host_ops) return false;
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    desktop_menu_.set_event_sink(sink);
    auto reg_all = [&](auto &...r) {
      return ((r.register_with(api->register_host_ops, api->unregister_host_ops,
                               &nve_runtime_register_wire_bridge) >= 0) && ...);
    };
    bool ok = reg_all(clipboard_reg_, filesystem_reg_, secure_store_reg_, linking_reg_,
                      system_env_reg_, haptics_reg_, desktop_menu_reg_);
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
    ok = ok && reg_all(webview_reg_, video_reg_);
#endif
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
    camera_reg_.setEventSink(sink);
    ok = ok && camera_reg_.registerWith(api->register_host_ops, api->unregister_host_ops,
                                        &nve_runtime_register_wire_bridge) >= 0;
#endif
    if (!ok) { unregisterAll(); return false; }
    linking_.setEventSink(sink);
    system_env_.startObserving(sink);
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
    webview_.setEventSink(sink);
    video_.setEventSink(sink);
#endif
    return true;
  } catch (...) { unregisterAll(); return false; }
}

void DirectOsModules::unregisterAll() noexcept {
  try {
    constexpr NveDirectEventSink kNullSink{nullptr, nullptr};
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
    video_.setEventSink(kNullSink);
    video_reg_.unregister();
    webview_.setEventSink(kNullSink);
    webview_reg_.unregister();
#endif
    linking_.setEventSink(kNullSink);
    system_env_.stopObserving();
    desktop_menu_.set_event_sink(kNullSink);
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
    camera_reg_.unregister();
#endif
    auto unreg_all = [](auto &...r) { (r.unregister(), ...); };
    unreg_all(desktop_menu_reg_, haptics_reg_, system_env_reg_, linking_reg_,
              secure_store_reg_, filesystem_reg_, clipboard_reg_);
  } catch (...) {}
}

}  // namespace nve::macos
