#import "NveIosOsModules.h"

#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES

#include "NveClipboardApple.h"
#include "NveFilesystemApple.h"
#include "NveHapticsApple.h"
#include "NveLinkingApple.h"
#include "NveSecureStoreApple.h"
#include "NveSystemEnvApple.h"

#include <atomic>
#include <memory>
#include <mutex>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace nve::ios {

namespace {

struct IosDirectOsBundle {
  nve::clipboard::apple::AppleClipboardHost clipboard;
  nve::filesystem::apple::AppleFilesystemHost filesystem;
  nve::secure_store::apple::AppleSecureStoreHost secure_store;
  nve::linking::apple::AppleLinkingHost linking;
  nve::system_env::apple::AppleSystemEnvHost system_env;
  nve::haptics::apple::AppleHapticsHost haptics;

  nve::hybrid::ClipboardHostRegistration clipboard_reg{clipboard};
  nve::hybrid::FilesystemHostRegistration filesystem_reg{filesystem};
  nve::hybrid::SecureStoreHostRegistration secure_store_reg{secure_store};
  nve::hybrid::LinkingHostRegistration linking_reg{linking};
  nve::hybrid::SystemEnvHostRegistration system_env_reg{system_env};
  nve::hybrid::HapticsHostRegistration haptics_reg{haptics};
  std::atomic<bool> torn_down{false};
};

std::mutex &bundle_mu() {
  static std::mutex mu;
  return mu;
}

std::shared_ptr<IosDirectOsBundle> &active_bundle() {
  static std::shared_ptr<IosDirectOsBundle> ptr;
  return ptr;
}

std::shared_ptr<IosDirectOsBundle> copy_active_bundle() {
  std::lock_guard<std::mutex> lock(bundle_mu());
  return active_bundle();
}

}  // namespace

bool register_os_modules(const NveRuntimeApi *api) noexcept {
  try {
    if (api == nullptr || api->register_host_ops == nullptr || api->unregister_host_ops == nullptr) {
      return false;
    }
    std::shared_ptr<IosDirectOsBundle> b;
    {
      std::lock_guard<std::mutex> lock(bundle_mu());
      if (active_bundle() != nullptr) return true;
      b = std::make_shared<IosDirectOsBundle>();
      const auto reg = api->register_host_ops;
      const auto unreg = api->unregister_host_ops;
      const auto wire = &nve_runtime_register_wire_bridge;
      const bool ok =
          b->clipboard_reg.register_with(reg, unreg, wire) >= 0 &&
          b->filesystem_reg.register_with(reg, unreg, wire) >= 0 &&
          b->secure_store_reg.register_with(reg, unreg, wire) >= 0 &&
          b->linking_reg.register_with(reg, unreg, wire) >= 0 &&
          b->system_env_reg.register_with(reg, unreg, wire) >= 0 &&
          b->haptics_reg.register_with(reg, unreg, wire) >= 0;
      if (!ok) return false;
      active_bundle() = b;
    }
    // Start observers & push initial retained snapshots strictly outside `bundle_mu()` to prevent
    // lock-order inversion with runtime/UI callbacks.
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    b->linking.setEventSink(sink);
    b->system_env.startObserving(sink);
    if (b->torn_down.load(std::memory_order_acquire)) {
      b->linking.setEventSink(NveDirectEventSink{nullptr, nullptr});
      b->system_env.stopObserving();
    }
    return true;
  } catch (...) {
    return false;
  }
}

void unregister_os_modules() noexcept {
  try {
    std::shared_ptr<IosDirectOsBundle> old;
    {
      std::lock_guard<std::mutex> lock(bundle_mu());
      old = std::move(active_bundle());
    }
    if (old) {
      old->torn_down.store(true, std::memory_order_release);
      old->linking.setEventSink(NveDirectEventSink{nullptr, nullptr});
      old->system_env.stopObserving();
      old->haptics_reg.unregister();
      old->system_env_reg.unregister();
      old->linking_reg.unregister();
      old->secure_store_reg.unregister();
      old->filesystem_reg.unregister();
      old->clipboard_reg.unregister();
    }
  } catch (...) {
  }
}

void notify_incoming_url(NSString *url, NveSurfaceToken target) noexcept {
  const char *utf8 = url.UTF8String;
  if (utf8 == nullptr) return;
  try {
    if (auto b = copy_active_bundle()) (void)b->linking.handleIncomingUrl(utf8, target);
  } catch (...) {
  }
}

void discard_surface_urls(uint32_t surface_id) noexcept {
  try {
    if (auto b = copy_active_bundle()) b->linking.discardSurface(surface_id);
  } catch (...) {
  }
}

void notify_theme_changed() noexcept {
  try {
    if (auto b = copy_active_bundle()) {
      (void)b->system_env.notifyThemeChanged();
    }
  } catch (...) {
  }
}

}  // namespace nve::ios

#endif
