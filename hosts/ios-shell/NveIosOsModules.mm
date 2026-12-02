#import "NveIosOsModules.h"

#if defined(NVE_ENABLE_OS_MODULES) && NVE_ENABLE_OS_MODULES

#include "NveClipboardApple.h"
#include "NveFilesystemApple.h"
#include "NveHapticsApple.h"
#include "NveLinkingApple.h"
#include "NveSecureStoreApple.h"
#include "NveSystemEnvApple.h"
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
#include "NveVideoApple.h"
#include "NveWebViewApple.h"
#endif

#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
#include "NveAppleCameraHost.hpp"
#endif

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
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
  nve::webview::apple::AppleWebViewHost webview;
  nve::hybrid::WebViewHostRegistration webview_reg{webview};
  nve::video::apple::AppleVideoHost video;
  nve::hybrid::VideoHostRegistration video_reg{video};
#endif
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
  nve::camera::apple::AppleCameraRegistration camera_reg;
#endif
  std::atomic<bool> torn_down{false};
};

std::mutex &bundle_mu() { static std::mutex mu; return mu; }
std::shared_ptr<IosDirectOsBundle> &active_bundle() { static std::shared_ptr<IosDirectOsBundle> p; return p; }
std::shared_ptr<IosDirectOsBundle> copy_active_bundle() { std::lock_guard<std::mutex> l(bundle_mu()); return active_bundle(); }

}  // namespace

bool register_os_modules(const NveRuntimeApi *api) noexcept {
  try {
    if (!api || !api->register_host_ops || !api->unregister_host_ops) return false;
    std::shared_ptr<IosDirectOsBundle> b;
    {
      std::lock_guard<std::mutex> lock(bundle_mu());
      if (active_bundle() != nullptr) return true;
      b = std::make_shared<IosDirectOsBundle>();
      auto reg_all = [&](auto &...r) {
        return ((r.register_with(api->register_host_ops, api->unregister_host_ops,
                                 &nve_runtime_register_wire_bridge) >= 0) && ...);
      };
      bool ok = reg_all(b->clipboard_reg, b->filesystem_reg, b->secure_store_reg,
                        b->linking_reg, b->system_env_reg, b->haptics_reg);
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
      ok = ok && reg_all(b->webview_reg, b->video_reg);
#endif
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
      ok = ok && b->camera_reg.registerWith(api->register_host_ops, api->unregister_host_ops,
                                            &nve_runtime_register_wire_bridge) >= 0;
#endif
      if (!ok) return false;
      active_bundle() = b;
    }
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    b->linking.setEventSink(sink);
    b->system_env.startObserving(sink);
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
    b->webview.setEventSink(sink);
    b->video.setEventSink(sink);
#endif
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
    b->camera_reg.setEventSink(sink);
#endif
    if (b->torn_down.load(std::memory_order_acquire)) {
      constexpr NveDirectEventSink kNullSink{nullptr, nullptr};
      b->linking.setEventSink(kNullSink);
      b->system_env.stopObserving();
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
      b->webview.setEventSink(kNullSink);
      b->video.setEventSink(kNullSink);
#endif
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
      b->camera_reg.setEventSink(kNullSink);
#endif
    }
    return true;
  } catch (...) { return false; }
}

void unregister_os_modules() noexcept {
  try {
    std::shared_ptr<IosDirectOsBundle> old;
    { std::lock_guard<std::mutex> lock(bundle_mu()); old = std::move(active_bundle()); }
    if (old) {
      constexpr NveDirectEventSink kNullSink{nullptr, nullptr};
      old->torn_down.store(true, std::memory_order_release);
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
      old->video.setEventSink(kNullSink);
      old->video_reg.unregister();
      old->webview.setEventSink(kNullSink);
      old->webview_reg.unregister();
#endif
      old->linking.setEventSink(kNullSink);
      old->system_env.stopObserving();
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
      old->camera_reg.unregister();
#endif
      auto unreg_all = [](auto &...r) { (r.unregister(), ...); };
      unreg_all(old->haptics_reg, old->system_env_reg, old->linking_reg,
                old->secure_store_reg, old->filesystem_reg, old->clipboard_reg);
    }
  } catch (...) {}
}

void notify_incoming_url(NSString *url, NveSurfaceToken target) noexcept {
  const char *utf8 = url.UTF8String;
  if (utf8 == nullptr) return;
  try { if (auto b = copy_active_bundle()) (void)b->linking.handleIncomingUrl(utf8, target); } catch (...) {}
}

void discard_surface_urls(uint32_t surface_id) noexcept {
  try { if (auto b = copy_active_bundle()) b->linking.discardSurface(surface_id); } catch (...) {}
}

#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
NveCameraAppleCore *active_camera_core() noexcept {
  auto b = copy_active_bundle();
  return b ? b->camera_reg.core() : nullptr;
}
#endif

}  // namespace nve::ios

#else  // !NVE_ENABLE_OS_MODULES

namespace nve::ios {
bool register_os_modules(const NveRuntimeApi *) noexcept { return true; }
void unregister_os_modules() noexcept {}
void notify_incoming_url(NSString *, NveSurfaceToken) noexcept {}
void discard_surface_urls(uint32_t) noexcept {}
}  // namespace nve::ios

#endif
