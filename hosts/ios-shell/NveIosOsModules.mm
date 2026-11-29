#import "NveIosOsModules.h"

#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES

#include "NveClipboardApple.h"
#include "NveFilesystemApple.h"
#include "NveHapticsApple.h"
#include "NveLinkingApple.h"
#include "NveSecureStoreApple.h"
#include "NveSystemEnvApple.h"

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
};

std::mutex &bundle_mu() {
  static std::mutex mu;
  return mu;
}

std::unique_ptr<IosDirectOsBundle> &active_bundle() {
  static std::unique_ptr<IosDirectOsBundle> ptr;
  return ptr;
}

}  // namespace

bool register_os_modules(const NveRuntimeApi *api) noexcept {
  if (api == nullptr || api->register_host_ops == nullptr || api->unregister_host_ops == nullptr) {
    return false;
  }
  std::lock_guard<std::mutex> lock(bundle_mu());
  if (active_bundle() != nullptr) return true;
  auto b = std::make_unique<IosDirectOsBundle>();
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
  const NveDirectEventSink sink{nullptr, api->direct_event_emit};
  b->linking.startObserving(sink);
  b->system_env.startObserving(sink);
  active_bundle() = std::move(b);
  return true;
}

void unregister_os_modules() noexcept {
  std::unique_ptr<IosDirectOsBundle> old;
  {
    std::lock_guard<std::mutex> lock(bundle_mu());
    old = std::move(active_bundle());
  }
  if (old) {
    old->linking.stopObserving();
    old->system_env.stopObserving();
  }
}

void notify_incoming_url(NSString *url, NveSurfaceToken target) noexcept {
  if (url.length == 0u) return;
  const char *utf8 = url.UTF8String;
  if (utf8 == nullptr || *utf8 == '\0') return;
  std::lock_guard<std::mutex> lock(bundle_mu());
  if (auto &b = active_bundle()) {
    (void)b->linking.handleIncomingUrl(utf8, target);
  }
}

void notify_theme_changed() noexcept {
  std::lock_guard<std::mutex> lock(bundle_mu());
  if (auto &b = active_bundle()) {
    (void)b->system_env.notifyThemeChanged();
  }
}

}  // namespace nve::ios

#endif
