#include "nv/os_modules/c_api.h"

#if defined(__APPLE__)
#include <apple/NativeViewAppSceneApple.hpp>
#include <apple/NativeViewClipboardApple.h>
#include <apple/NativeViewFilesystemApple.h>
#include <apple/NativeViewHapticsApple.h>
#include <apple/NativeViewLinkingApple.h>
#include <apple/NativeViewSecureStoreApple.h>
#include <apple/NativeViewSystemEnvApple.h>
#elif defined(_WIN32)
#include <nv/haptics/unsupported_haptics_host.hpp>
#include <windows/NvClipboardWin.hpp>
#include <windows/NvFilesystemWin.hpp>
#include <windows/NvLinkingWin.hpp>
#include <windows/NvSecureStoreWin.hpp>
#include <windows/NvSystemEnvWin.hpp>
#else
#include <linux/NvFilesystemLinux.hpp>
#include <linux/NvLinkingLinux.hpp>
#include <linux/NvSecureStoreLinux.hpp>
#include <linux/NvSystemEnvLinux.hpp>
#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nv/haptics/unsupported_haptics_host.hpp>
#endif

#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>

namespace {

#if !defined(__APPLE__) && !defined(_WIN32)
class UnsupportedClipboardHost final : public nv::hybrid::HybridClipboardHost {
 public:
  std::optional<std::string> readText(NvSurfaceToken /*surface*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "native clipboard requires a desktop display host");
  }
  void writeText(NvSurfaceToken /*surface*/, std::string_view /*text*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "native clipboard requires a desktop display host");
  }
  bool hasText(NvSurfaceToken /*surface*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "native clipboard requires a desktop display host");
  }
  void clear(NvSurfaceToken /*surface*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "native clipboard requires a desktop display host");
  }
  void readTextAsync(
      NvSurfaceToken /*surface*/,
      uint64_t /*request_id*/,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override {
    if (on_done) on_done(NV_MOD_UNSUPPORTED, std::nullopt);
  }
  void writeTextAsync(
      NvSurfaceToken /*surface*/,
      uint64_t /*request_id*/,
      std::string_view /*text*/,
      std::function<void(int32_t)> on_done) override {
    if (on_done) on_done(NV_MOD_UNSUPPORTED);
  }
  void cancel(NvSurfaceToken /*surface*/, uint64_t /*request_id*/) override {}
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
using PlatformHapticsHost = nv::haptics::UnsupportedHapticsHost;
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

}  // extern "C"
