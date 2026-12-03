#import "NveIosOsModules.h"

#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES

#import "RCTNveComponentView.h"

#include "NveAppSceneUiKit.h"
#include "NveClipboardApple.h"
#include "NveFilesystemApple.h"
#include "NveHapticsApple.h"
#include "NveLinkingApple.h"
#include "NveSecureStoreApple.h"
#include "NveSystemEnvApple.h"
#include <nve_host_modules.generated.h>

#include <atomic>
#include <memory>
#include <mutex>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace nve::ios {
namespace {

struct IosDirectOsBundle {
  nve::app_scene::apple::UiKitAppSceneHost app_scene;
  nve::clipboard::apple::AppleClipboardHost clipboard;
  nve::filesystem::apple::AppleFilesystemHost filesystem;
  nve::secure_store::apple::AppleSecureStoreHost secure_store;
  nve::linking::apple::AppleLinkingHost linking;
  nve::system_env::apple::AppleSystemEnvHost system_env;
  nve::haptics::apple::AppleHapticsHost haptics;

  nve::hybrid::AppSceneHostRegistration app_scene_reg{app_scene};
  nve::hybrid::ClipboardHostRegistration clipboard_reg{clipboard};
  nve::hybrid::FilesystemHostRegistration filesystem_reg{filesystem};
  nve::hybrid::SecureStoreHostRegistration secure_store_reg{secure_store};
  nve::hybrid::LinkingHostRegistration linking_reg{linking};
  nve::hybrid::SystemEnvHostRegistration system_env_reg{system_env};
  nve::hybrid::HapticsHostRegistration haptics_reg{haptics};
  nve::host_modules::OptionalDirectModules optional_modules{};
  std::atomic<bool> torn_down{false};
};

std::mutex &bundle_mu() { static std::mutex mu; return mu; }
std::shared_ptr<IosDirectOsBundle> &active_bundle() { static std::shared_ptr<IosDirectOsBundle> p; return p; }
std::shared_ptr<IosDirectOsBundle> copy_active_bundle() { std::lock_guard<std::mutex> l(bundle_mu()); return active_bundle(); }

void set_event_sinks(IosDirectOsBundle &b, NveDirectEventSink sink) {
  b.app_scene.setEventSink(sink);
  b.linking.setEventSink(sink);
  if (sink.emit_fn) b.system_env.startObserving(sink);
  else b.system_env.stopObserving();
  b.optional_modules.activate_sinks(sink);
}

}  // namespace

bool register_os_modules(const NveRuntimeApi *api) noexcept {
  try {
    if (!api || !api->register_host_ops || !api->unregister_host_ops) return false;
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    std::shared_ptr<IosDirectOsBundle> b;
    {
      std::lock_guard<std::mutex> lock(bundle_mu());
      if (active_bundle() != nullptr) return true;
      b = std::make_shared<IosDirectOsBundle>();
      b->optional_modules.set_event_sink(sink);
      auto reg_all = [&](auto &...r) {
        return ((r.register_with(api->register_host_ops, api->unregister_host_ops,
                                 &nve_runtime_register_wire_bridge) >= 0) && ...);
      };
      const bool ok = reg_all(b->app_scene_reg, b->clipboard_reg, b->filesystem_reg,
                              b->secure_store_reg, b->linking_reg, b->system_env_reg,
                              b->haptics_reg, b->optional_modules);
      if (!ok) {
        b->optional_modules.unregister();
        return false;
      }
      active_bundle() = b;
    }
    set_event_sinks(*b, sink);
    if (b->torn_down.load(std::memory_order_acquire)) {
      set_event_sinks(*b, NveDirectEventSink{nullptr, nullptr});
    }
    return true;
  } catch (...) { return false; }
}

void unregister_os_modules() noexcept {
  try {
    std::shared_ptr<IosDirectOsBundle> old;
    { std::lock_guard<std::mutex> lock(bundle_mu()); old = std::move(active_bundle()); }
    if (old) {
      old->torn_down.store(true, std::memory_order_release);
      old->optional_modules.unregister();
      set_event_sinks(*old, NveDirectEventSink{nullptr, nullptr});
      auto unreg_all = [](auto &...r) { (r.unregister(), ...); };
      unreg_all(old->haptics_reg, old->system_env_reg, old->linking_reg,
                old->secure_store_reg, old->filesystem_reg, old->clipboard_reg,
                old->app_scene_reg);
    }
  } catch (...) {}
}

void register_view_plugins(RCTNveComponentView *componentView) noexcept {
  if (auto b = copy_active_bundle()) {
    nve::host_modules::register_view_plugins(componentView, b->optional_modules);
  } else {
    nve::host_modules::OptionalDirectModules empty{};
    nve::host_modules::register_view_plugins(componentView, empty);
  }
}

void notify_incoming_url(NSString *url, NveSurfaceToken target) noexcept {
  const char *utf8 = url.UTF8String;
  if (utf8 == nullptr) return;
  try { if (auto b = copy_active_bundle()) (void)b->linking.handleIncomingUrl(utf8, target); } catch (...) {}
}

void discard_surface_urls(uint32_t surface_id) noexcept {
  try { if (auto b = copy_active_bundle()) b->linking.discardSurface(surface_id); } catch (...) {}
}

void notify_theme_changed() noexcept {
  try { if (auto b = copy_active_bundle()) (void)b->system_env.notifyThemeChanged(); } catch (...) {}
}

}  // namespace nve::ios
#endif
