#include "nv/os_modules/c_api.h"

#if defined(__APPLE__)
#include <nv/app_scene/apple/host.hpp>
#include <nv/clipboard/apple/host.h>
#include <nv/filesystem/apple/host.h>
#include <nv/haptics/apple/host.h>
#include <nv/linking/apple/host.h>
#include <nv/secure_store/apple/host.h>
#include <nv/system_env/apple/host.h>
#elif defined(_WIN32)
#include <nv/haptics/windows/host.hpp>
#include <nv/clipboard/windows/host.hpp>
#include <nv/filesystem/windows/host.hpp>
#include <nv/linking/windows/host.hpp>
#include <nv/secure_store/windows/host.hpp>
#include <nv/system_env/windows/host.hpp>
#else
#include <nv/filesystem/linux/host.hpp>
#include <nv/linking/linux/host.hpp>
#include <nv/secure_store/linux/host.hpp>
#include <nv/system_env/linux/host.hpp>
#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nv/haptics/unsupported_haptics_host.hpp>
#endif

#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

namespace {

#if !defined(__APPLE__) && !defined(_WIN32)
using Rich = nv::hybrid::RichClipboardPayload;
using Png = std::vector<uint8_t>;
using Paths = std::vector<std::string>;
template <typename T>
using Read = std::function<void(int32_t, std::optional<T>)>;
using Written = std::function<void(int32_t)>;

class UnsupportedClipboardHost final : public nv::hybrid::ClipboardProvider {
 public:
  std::optional<std::string> readText(NvSurfaceToken) override { unsupported(); }
  void writeText(NvSurfaceToken, std::string_view) override { unsupported(); }
  bool hasText(NvSurfaceToken) override { unsupported(); }
  void clear(NvSurfaceToken) override { unsupported(); }
  void readTextAsync(NvSurfaceToken, uint64_t, Read<std::string> done) override { refuse(done); }
  void writeTextAsync(NvSurfaceToken, uint64_t, std::string_view, Written done) override { refuse(done); }
  std::optional<Rich> readRich(NvSurfaceToken) override { unsupported(); }
  void writeRich(NvSurfaceToken, const Rich&) override { unsupported(); }
  bool hasFormat(NvSurfaceToken, nv::hybrid::ClipboardFormat) override { unsupported(); }
  void readRichAsync(NvSurfaceToken, uint64_t, Read<Rich> done) override { refuse(done); }
  void writeRichAsync(NvSurfaceToken, uint64_t, const Rich&, Written done) override { refuse(done); }
  std::optional<Png> readImagePng(NvSurfaceToken) override { unsupported(); }
  void writeImagePng(NvSurfaceToken, nv::host::ByteView) override { unsupported(); }
  void readImagePngAsync(NvSurfaceToken, uint64_t, Read<Png> done) override { refuse(done); }
  void writeImagePngAsync(NvSurfaceToken, uint64_t, nv::host::ByteView, Written done) override { refuse(done); }
  std::optional<Paths> readFiles(NvSurfaceToken) override { unsupported(); }
  void writeFiles(NvSurfaceToken, const Paths&) override { unsupported(); }
  void readFilesAsync(NvSurfaceToken, uint64_t, Read<Paths> done) override { refuse(done); }
  void writeFilesAsync(NvSurfaceToken, uint64_t, const Paths&, Written done) override { refuse(done); }

 private:
  [[noreturn]] static void unsupported() {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "native clipboard requires a desktop display host");
  }
  template <typename T>
  static void refuse(const Read<T>& done) {
    if (done) done(NV_MOD_UNSUPPORTED, std::nullopt);
  }
  static void refuse(const Written& done) {
    if (done) done(NV_MOD_UNSUPPORTED);
  }
};
#endif

#if defined(__APPLE__)
using PlatformClipboardHost = nv::clipboard::apple::AppleClipboardHost;
using PlatformFilesystemHost = nv::filesystem::apple::AppleFilesystemHost;
using PlatformHapticsHost = nv::haptics::apple::AppleHapticsHost;
using PlatformSecureStoreHost = nv::secure_store::apple::AppleSecureStoreHost;
using PlatformLinkingHost = nv::linking::apple::AppleLinkingHost;
using PlatformSystemEnvHost = nv::system_env::apple::AppleSystemEnvHost;
#elif defined(_WIN32)
using PlatformClipboardHost = nv::clipboard_win::WinClipboardHost;
using PlatformFilesystemHost = nv::filesystem_win::WinFilesystemHost;
using PlatformHapticsHost = nv::haptics_win::WinHapticsHost;
using PlatformSecureStoreHost = nv::secure_store_win::WinSecureStoreHost;
using PlatformLinkingHost = nv::linking_win::WinLinkingHost;
using PlatformSystemEnvHost = nv::system_env_win::WinSystemEnvHost;
#else
using PlatformClipboardHost = UnsupportedClipboardHost;
using PlatformFilesystemHost = nv::filesystem_linux::LinuxFilesystemHost;
using PlatformHapticsHost = nv::haptics::UnsupportedHapticsHost;
using PlatformSecureStoreHost = nv::secure_store_linux::LinuxSecureStoreHost;
using PlatformLinkingHost = nv::linking_linux::LinuxLinkingHost;
using PlatformSystemEnvHost = nv::system_env_linux::LinuxSystemEnvHost;
#endif

template <typename Host, typename Reg>
struct OwnedBundle {
  Host host;
  Reg reg;

  template <typename... Args>
  explicit OwnedBundle(Args&&... args) : host(std::forward<Args>(args)...), reg(host) {}
};

template <typename Bundle, typename Ops>
class OwnedOpsPool {
 public:
  const Ops* insert(std::shared_ptr<Bundle> bundle) {
    const Ops* ptr = bundle->reg.ops();
    std::lock_guard<std::mutex> lock(mu_);
    live_.emplace(ptr, std::move(bundle));
    return ptr;
  }

  std::shared_ptr<Bundle> find(const Ops* ptr) noexcept {
    if (ptr == nullptr) return nullptr;
    std::lock_guard<std::mutex> lock(mu_);
    const auto it = live_.find(ptr);
    return it == live_.end() ? nullptr : it->second;
  }

  void erase(const Ops* ptr) noexcept {
    if (ptr == nullptr) return;
    std::shared_ptr<Bundle> doomed;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = live_.find(ptr);
      if (it == live_.end()) return;
      doomed = std::move(it->second);
      live_.erase(it);
    }
    doomed.reset();
  }

 private:
  std::mutex mu_;
  std::unordered_map<const Ops*, std::shared_ptr<Bundle>> live_;
};

using ClipboardBundle = OwnedBundle<PlatformClipboardHost, nv::hybrid::ClipboardHostRegistration>;
using FilesystemBundle =
    OwnedBundle<PlatformFilesystemHost, nv::hybrid::FilesystemHostRegistration>;
using HapticsBundle = OwnedBundle<PlatformHapticsHost, nv::hybrid::HapticsHostRegistration>;
using SecureStoreBundle =
    OwnedBundle<PlatformSecureStoreHost, nv::hybrid::SecureStoreHostRegistration>;
using LinkingBundle = OwnedBundle<PlatformLinkingHost, nv::hybrid::LinkingHostRegistration>;
using SystemEnvBundle = OwnedBundle<PlatformSystemEnvHost, nv::hybrid::SystemEnvHostRegistration>;

OwnedOpsPool<ClipboardBundle, NvModClipboardHostOps>& clipboard_pool() {
  static auto* const pool = new OwnedOpsPool<ClipboardBundle, NvModClipboardHostOps>();
  return *pool;
}

OwnedOpsPool<FilesystemBundle, NvModFilesystemHostOps>& filesystem_pool() {
  static auto* const pool = new OwnedOpsPool<FilesystemBundle, NvModFilesystemHostOps>();
  return *pool;
}

OwnedOpsPool<HapticsBundle, NvModHapticsHostOps>& haptics_pool() {
  static auto* const pool = new OwnedOpsPool<HapticsBundle, NvModHapticsHostOps>();
  return *pool;
}

OwnedOpsPool<SecureStoreBundle, NvModSecureStoreHostOps>& secure_store_pool() {
  static auto* const pool = new OwnedOpsPool<SecureStoreBundle, NvModSecureStoreHostOps>();
  return *pool;
}

OwnedOpsPool<LinkingBundle, NvModLinkingHostOps>& linking_pool() {
  static auto* const pool = new OwnedOpsPool<LinkingBundle, NvModLinkingHostOps>();
  return *pool;
}

OwnedOpsPool<SystemEnvBundle, NvModSystemEnvHostOps>& system_env_pool() {
  static auto* const pool = new OwnedOpsPool<SystemEnvBundle, NvModSystemEnvHostOps>();
  return *pool;
}

#if defined(__APPLE__)
using AppSceneBundle =
    OwnedBundle<nv::app_scene::AppleAppSceneHost, nv::hybrid::AppSceneHostRegistration>;

OwnedOpsPool<AppSceneBundle, NvModAppSceneHostOps>& app_scene_pool() {
  static auto* const pool = new OwnedOpsPool<AppSceneBundle, NvModAppSceneHostOps>();
  return *pool;
}
#endif

struct RuntimeAttachment {
  std::unique_ptr<ClipboardBundle> clipboard;
  std::unique_ptr<FilesystemBundle> filesystem;
  std::unique_ptr<HapticsBundle> haptics;
  std::unique_ptr<SecureStoreBundle> secure_store;
  std::unique_ptr<LinkingBundle> linking;
  std::unique_ptr<SystemEnvBundle> system_env;
#if defined(__APPLE__)
  std::unique_ptr<AppSceneBundle> app_scene;
#endif
};

}  // namespace

extern "C" {

uint32_t nv_os_modules_abi_version(void) { return NV_OS_MODULES_C_ABI_VERSION; }

const NvModClipboardHostOps* nv_os_modules_clipboard_create(void) {
  return nv_os_modules_clipboard_create_named(nullptr);
}

const NvModClipboardHostOps* nv_os_modules_clipboard_create_named(const char* name) {
  try {
#if defined(__APPLE__)
    std::optional<std::string> pb_name;
    if (name != nullptr && name[0] != '\0') {
      pb_name = std::string(name);
    }
    return clipboard_pool().insert(std::make_shared<ClipboardBundle>(std::move(pb_name)));
#else
    (void)name;
    return clipboard_pool().insert(std::make_shared<ClipboardBundle>());
#endif
  } catch (...) {
    return nullptr;
  }
}

void nv_os_modules_clipboard_destroy(const NvModClipboardHostOps* ops) {
  clipboard_pool().erase(ops);
}

const NvModFilesystemHostOps* nv_os_modules_filesystem_create(void) {
  try {
    return filesystem_pool().insert(std::make_shared<FilesystemBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nv_os_modules_filesystem_destroy(const NvModFilesystemHostOps* ops) {
  filesystem_pool().erase(ops);
}

const NvModHapticsHostOps* nv_os_modules_haptics_create(void) {
  try {
    return haptics_pool().insert(std::make_shared<HapticsBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nv_os_modules_haptics_destroy(const NvModHapticsHostOps* ops) { haptics_pool().erase(ops); }

const NvModSecureStoreHostOps* nv_os_modules_secure_store_create(void) {
  try {
    return secure_store_pool().insert(std::make_shared<SecureStoreBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nv_os_modules_secure_store_destroy(const NvModSecureStoreHostOps* ops) {
  secure_store_pool().erase(ops);
}

const NvModLinkingHostOps* nv_os_modules_linking_create(void) {
  try {
    return linking_pool().insert(std::make_shared<LinkingBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nv_os_modules_linking_destroy(const NvModLinkingHostOps* ops) { linking_pool().erase(ops); }

void nv_os_modules_linking_set_event_sink(
    const NvModLinkingHostOps* ops, NvDirectEventSink sink) {
  if (auto b = linking_pool().find(ops)) {
    b->host.set_event_sink(sink);
  }
}

int32_t nv_os_modules_linking_on_url_opened(
    const NvModLinkingHostOps* ops,
    const uint8_t* url,
    size_t url_len,
    NvSurfaceToken target) {
  if (url_len > 0u && url == nullptr) return NV_MOD_INVALID_ARG;
  auto b = linking_pool().find(ops);
  if (!b) return NV_MOD_NULL_HANDLE;
  const std::string_view sv(reinterpret_cast<const char*>(url), url_len);
  return b->host.deliver_incoming_url(sv, target);
}

void nv_os_modules_linking_discard_surface(
    const NvModLinkingHostOps* ops, uint32_t surface_id) {
  if (auto b = linking_pool().find(ops)) {
    b->host.discard_surface(surface_id);
  }
}

const NvModSystemEnvHostOps* nv_os_modules_system_env_create(void) {
  try {
    return system_env_pool().insert(std::make_shared<SystemEnvBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nv_os_modules_system_env_destroy(const NvModSystemEnvHostOps* ops) {
  if (auto b = system_env_pool().find(ops)) {
    b->host.stop_watching();
  }
  system_env_pool().erase(ops);
}

int32_t nv_os_modules_system_env_start_watching(
    const NvModSystemEnvHostOps* ops,
    NvDirectEventSink sink,
    uint8_t seed_retained,
    NvSurfaceToken target) {
  auto b = system_env_pool().find(ops);
  if (!b) return NV_MOD_NULL_HANDLE;
  try {
    b->host.start_watching(sink, target, seed_retained != 0u);
    return NV_MOD_OK;
  } catch (...) {
    return NV_MOD_INTERNAL_ERROR;
  }
}

void nv_os_modules_system_env_stop_watching(const NvModSystemEnvHostOps* ops) {
  if (auto b = system_env_pool().find(ops)) {
    b->host.stop_watching();
  }
}

int32_t nv_os_modules_system_env_notify_theme_changed(
    const NvModSystemEnvHostOps* ops, NvSurfaceToken target) {
  auto b = system_env_pool().find(ops);
  if (!b) return NV_MOD_NULL_HANDLE;
  try {
#if defined(__APPLE__)
    return b->host.notifyThemeChanged(std::nullopt, target);
#else
    (void)target;
    b->host.notify_theme_changed(true);
    return NV_MOD_OK;
#endif
  } catch (...) {
    return NV_MOD_INTERNAL_ERROR;
  }
}

int32_t nv_os_modules_system_env_notify_locale_changed(
    const NvModSystemEnvHostOps* ops, NvSurfaceToken target) {
  auto b = system_env_pool().find(ops);
  if (!b) return NV_MOD_NULL_HANDLE;
  try {
#if defined(__APPLE__)
    return b->host.notifyLocaleChanged(std::nullopt, target);
#else
    (void)target;
    b->host.notify_locale_changed(true);
    return NV_MOD_OK;
#endif
  } catch (...) {
    return NV_MOD_INTERNAL_ERROR;
  }
}

const NvModAppSceneHostOps* nv_os_modules_app_scene_create(void) {
#if defined(__APPLE__)
  try {
    return app_scene_pool().insert(std::make_shared<AppSceneBundle>());
  } catch (...) {
    return nullptr;
  }
#else
  return nullptr;
#endif
}

void nv_os_modules_app_scene_destroy(const NvModAppSceneHostOps* ops) {
#if defined(__APPLE__)
  if (auto b = app_scene_pool().find(ops)) {
    b->host.shutdown();
  }
  app_scene_pool().erase(ops);
#else
  (void)ops;
#endif
}

void nv_os_modules_app_scene_set_event_sink(
    const NvModAppSceneHostOps* ops, NvDirectEventSink sink) {
#if defined(__APPLE__)
  if (auto b = app_scene_pool().find(ops)) {
    b->host.set_event_sink(sink);
  }
#else
  (void)ops;
  (void)sink;
#endif
}

void* nv_os_modules_runtime_attach(
    const NvRuntimeApi* api,
    NvOsModulesRegisterWireBridgeFn register_wire_bridge,
    const char* clipboard_pasteboard_name,
    uint8_t watch_system_env) {
  if (api == nullptr || api->register_host_ops == nullptr || api->unregister_host_ops == nullptr) {
    return nullptr;
  }
  try {
    auto att = std::make_unique<RuntimeAttachment>();
#if defined(__APPLE__)
    std::optional<std::string> pb_name;
    if (clipboard_pasteboard_name != nullptr && clipboard_pasteboard_name[0] != '\0') {
      pb_name = std::string(clipboard_pasteboard_name);
    }
    att->clipboard = std::make_unique<ClipboardBundle>(std::move(pb_name));
    att->app_scene = std::make_unique<AppSceneBundle>();
#else
    (void)clipboard_pasteboard_name;
    att->clipboard = std::make_unique<ClipboardBundle>();
#endif
    att->filesystem = std::make_unique<FilesystemBundle>();
    att->haptics = std::make_unique<HapticsBundle>();
    att->secure_store = std::make_unique<SecureStoreBundle>();
    att->linking = std::make_unique<LinkingBundle>();
    att->system_env = std::make_unique<SystemEnvBundle>();

    auto* typed_wire_reg = reinterpret_cast<NvDirectRegisterWireBridgeFn>(register_wire_bridge);
    auto reg_one = [&](auto& bundle) {
      (void)bundle->reg.register_with(
          api->register_host_ops, api->unregister_host_ops, typed_wire_reg);
    };
    reg_one(att->clipboard);
    reg_one(att->filesystem);
    reg_one(att->haptics);
    reg_one(att->secure_store);
    reg_one(att->linking);
    reg_one(att->system_env);
#if defined(__APPLE__)
    reg_one(att->app_scene);
#endif

    const NvDirectEventSink sink{nullptr, api->direct_event_emit};
    att->linking->host.set_event_sink(sink);
#if defined(__APPLE__)
    att->app_scene->host.set_event_sink(sink);
#endif
    if (watch_system_env != 0u && api->direct_event_emit != nullptr) {
      att->system_env->host.start_watching(sink, NvSurfaceToken{0u, 0u}, true);
    }
    return att.release();
  } catch (...) {
    return nullptr;
  }
}

void nv_os_modules_runtime_detach(void* handle) {
  if (handle == nullptr) return;
  std::unique_ptr<RuntimeAttachment> att(static_cast<RuntimeAttachment*>(handle));
  if (att->system_env) {
    att->system_env->host.stop_watching();
    att->system_env->reg.unregister();
  }
  if (att->linking) {
    att->linking->host.set_event_sink(NvDirectEventSink{nullptr, nullptr});
    att->linking->reg.unregister();
  }
#if defined(__APPLE__)
  if (att->app_scene) {
    att->app_scene->host.set_event_sink(NvDirectEventSink{nullptr, nullptr});
    att->app_scene->host.shutdown();
    att->app_scene->reg.unregister();
  }
#endif
  if (att->secure_store) att->secure_store->reg.unregister();
  if (att->haptics) att->haptics->reg.unregister();
  if (att->filesystem) att->filesystem->reg.unregister();
  if (att->clipboard) att->clipboard->reg.unregister();
}

}  // extern "C"
