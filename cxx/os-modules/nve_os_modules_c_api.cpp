#include "nve/os_modules/c_api.h"

#if defined(__APPLE__)
#include <apple/NveAppSceneApple.hpp>
#include <apple/NveClipboardApple.h>
#include <apple/NveFilesystemApple.h>
#include <apple/NveHapticsApple.h>
#include <apple/NveLinkingApple.h>
#include <apple/NveSecureStoreApple.h>
#include <apple/NveSystemEnvApple.h>
#elif defined(_WIN32)
#include <nve/haptics/unsupported_haptics_host.hpp>
#include <windows/NveClipboardWin.hpp>
#include <windows/NveFilesystemWin.hpp>
#include <windows/NveLinkingWin.hpp>
#include <windows/NveSecureStoreWin.hpp>
#include <windows/NveSystemEnvWin.hpp>
#else
#include <linux/NveFilesystemLinux.hpp>
#include <linux/NveLinkingLinux.hpp>
#include <linux/NveSecureStoreLinux.hpp>
#include <linux/NveSystemEnvLinux.hpp>
#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nve/haptics/unsupported_haptics_host.hpp>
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
class UnsupportedClipboardHost final : public nve::hybrid::HybridClipboardHost {
 public:
  std::optional<std::string> readText(NveSurfaceToken /*surface*/) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "native clipboard requires a desktop display host");
  }
  void writeText(NveSurfaceToken /*surface*/, std::string_view /*text*/) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "native clipboard requires a desktop display host");
  }
  bool hasText(NveSurfaceToken /*surface*/) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "native clipboard requires a desktop display host");
  }
  void clear(NveSurfaceToken /*surface*/) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "native clipboard requires a desktop display host");
  }
  void readTextAsync(
      NveSurfaceToken /*surface*/,
      uint64_t /*request_id*/,
      std::function<void(int32_t, std::optional<std::string>)> on_done) override {
    if (on_done) on_done(NVE_MOD_UNSUPPORTED, std::nullopt);
  }
  void writeTextAsync(
      NveSurfaceToken /*surface*/,
      uint64_t /*request_id*/,
      std::string_view /*text*/,
      std::function<void(int32_t)> on_done) override {
    if (on_done) on_done(NVE_MOD_UNSUPPORTED);
  }
  void cancel(NveSurfaceToken /*surface*/, uint64_t /*request_id*/) override {}
};
#endif

#if defined(__APPLE__)
using PlatformClipboardHost = nve::clipboard::apple::AppleClipboardHost;
using PlatformFilesystemHost = nve::filesystem::apple::AppleFilesystemHost;
using PlatformHapticsHost = nve::haptics::apple::AppleHapticsHost;
using PlatformSecureStoreHost = nve::secure_store::apple::AppleSecureStoreHost;
using PlatformLinkingHost = nve::linking::apple::AppleLinkingHost;
using PlatformSystemEnvHost = nve::system_env::apple::AppleSystemEnvHost;
#elif defined(_WIN32)
using PlatformClipboardHost = nve::clipboard_win::WinClipboardHost;
using PlatformFilesystemHost = nve::filesystem_win::WinFilesystemHost;
using PlatformHapticsHost = nve::haptics::UnsupportedHapticsHost;
using PlatformSecureStoreHost = nve::secure_store_win::WinSecureStoreHost;
using PlatformLinkingHost = nve::linking_win::WinLinkingHost;
using PlatformSystemEnvHost = nve::system_env_win::WinSystemEnvHost;
#else
using PlatformClipboardHost = UnsupportedClipboardHost;
using PlatformFilesystemHost = nve::filesystem_linux::LinuxFilesystemHost;
using PlatformHapticsHost = nve::haptics::UnsupportedHapticsHost;
using PlatformSecureStoreHost = nve::secure_store_linux::LinuxSecureStoreHost;
using PlatformLinkingHost = nve::linking_linux::LinuxLinkingHost;
using PlatformSystemEnvHost = nve::system_env_linux::LinuxSystemEnvHost;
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

using ClipboardBundle = OwnedBundle<PlatformClipboardHost, nve::hybrid::ClipboardHostRegistration>;
using FilesystemBundle =
    OwnedBundle<PlatformFilesystemHost, nve::hybrid::FilesystemHostRegistration>;
using HapticsBundle = OwnedBundle<PlatformHapticsHost, nve::hybrid::HapticsHostRegistration>;
using SecureStoreBundle =
    OwnedBundle<PlatformSecureStoreHost, nve::hybrid::SecureStoreHostRegistration>;
using LinkingBundle = OwnedBundle<PlatformLinkingHost, nve::hybrid::LinkingHostRegistration>;
using SystemEnvBundle = OwnedBundle<PlatformSystemEnvHost, nve::hybrid::SystemEnvHostRegistration>;

OwnedOpsPool<ClipboardBundle, NveModClipboardHostOps>& clipboard_pool() {
  static auto* const pool = new OwnedOpsPool<ClipboardBundle, NveModClipboardHostOps>();
  return *pool;
}

OwnedOpsPool<FilesystemBundle, NveModFilesystemHostOps>& filesystem_pool() {
  static auto* const pool = new OwnedOpsPool<FilesystemBundle, NveModFilesystemHostOps>();
  return *pool;
}

OwnedOpsPool<HapticsBundle, NveModHapticsHostOps>& haptics_pool() {
  static auto* const pool = new OwnedOpsPool<HapticsBundle, NveModHapticsHostOps>();
  return *pool;
}

OwnedOpsPool<SecureStoreBundle, NveModSecureStoreHostOps>& secure_store_pool() {
  static auto* const pool = new OwnedOpsPool<SecureStoreBundle, NveModSecureStoreHostOps>();
  return *pool;
}

OwnedOpsPool<LinkingBundle, NveModLinkingHostOps>& linking_pool() {
  static auto* const pool = new OwnedOpsPool<LinkingBundle, NveModLinkingHostOps>();
  return *pool;
}

OwnedOpsPool<SystemEnvBundle, NveModSystemEnvHostOps>& system_env_pool() {
  static auto* const pool = new OwnedOpsPool<SystemEnvBundle, NveModSystemEnvHostOps>();
  return *pool;
}

#if defined(__APPLE__)
using AppSceneBundle =
    OwnedBundle<nve::app_scene::AppleAppSceneHost, nve::hybrid::AppSceneHostRegistration>;

OwnedOpsPool<AppSceneBundle, NveModAppSceneHostOps>& app_scene_pool() {
  static auto* const pool = new OwnedOpsPool<AppSceneBundle, NveModAppSceneHostOps>();
  return *pool;
}
#endif

}  // namespace

extern "C" {

uint32_t nve_os_modules_abi_version(void) { return NVE_OS_MODULES_C_ABI_VERSION; }

const NveModClipboardHostOps* nve_os_modules_clipboard_create(void) {
  return nve_os_modules_clipboard_create_named(nullptr);
}

const NveModClipboardHostOps* nve_os_modules_clipboard_create_named(const char* name) {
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

void nve_os_modules_clipboard_destroy(const NveModClipboardHostOps* ops) {
  clipboard_pool().erase(ops);
}

const NveModFilesystemHostOps* nve_os_modules_filesystem_create(void) {
  try {
    return filesystem_pool().insert(std::make_shared<FilesystemBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nve_os_modules_filesystem_destroy(const NveModFilesystemHostOps* ops) {
  filesystem_pool().erase(ops);
}

const NveModHapticsHostOps* nve_os_modules_haptics_create(void) {
  try {
    return haptics_pool().insert(std::make_shared<HapticsBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nve_os_modules_haptics_destroy(const NveModHapticsHostOps* ops) { haptics_pool().erase(ops); }

const NveModSecureStoreHostOps* nve_os_modules_secure_store_create(void) {
  try {
    return secure_store_pool().insert(std::make_shared<SecureStoreBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nve_os_modules_secure_store_destroy(const NveModSecureStoreHostOps* ops) {
  secure_store_pool().erase(ops);
}

const NveModLinkingHostOps* nve_os_modules_linking_create(void) {
  try {
    return linking_pool().insert(std::make_shared<LinkingBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nve_os_modules_linking_destroy(const NveModLinkingHostOps* ops) { linking_pool().erase(ops); }

void nve_os_modules_linking_set_event_sink(
    const NveModLinkingHostOps* ops, NveDirectEventSink sink) {
  if (auto b = linking_pool().find(ops)) {
    b->host.set_event_sink(sink);
  }
}

int32_t nve_os_modules_linking_on_url_opened(
    const NveModLinkingHostOps* ops,
    const uint8_t* url,
    size_t url_len,
    NveSurfaceToken target) {
  if (url_len > 0u && url == nullptr) return NVE_MOD_INVALID_ARG;
  auto b = linking_pool().find(ops);
  if (!b) return NVE_MOD_NULL_HANDLE;
  const std::string_view sv(reinterpret_cast<const char*>(url), url_len);
  return b->host.deliver_incoming_url(sv, target);
}

void nve_os_modules_linking_discard_surface(
    const NveModLinkingHostOps* ops, uint32_t surface_id) {
  if (auto b = linking_pool().find(ops)) {
    b->host.discard_surface(surface_id);
  }
}

const NveModSystemEnvHostOps* nve_os_modules_system_env_create(void) {
  try {
    return system_env_pool().insert(std::make_shared<SystemEnvBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nve_os_modules_system_env_destroy(const NveModSystemEnvHostOps* ops) {
  if (auto b = system_env_pool().find(ops)) {
    b->host.stop_watching();
  }
  system_env_pool().erase(ops);
}

int32_t nve_os_modules_system_env_start_watching(
    const NveModSystemEnvHostOps* ops,
    NveDirectEventSink sink,
    uint8_t seed_retained,
    NveSurfaceToken target) {
  auto b = system_env_pool().find(ops);
  if (!b) return NVE_MOD_NULL_HANDLE;
  try {
    b->host.start_watching(sink, target, seed_retained != 0u);
    return NVE_MOD_OK;
  } catch (...) {
    return NVE_MOD_INTERNAL_ERROR;
  }
}

void nve_os_modules_system_env_stop_watching(const NveModSystemEnvHostOps* ops) {
  if (auto b = system_env_pool().find(ops)) {
    b->host.stop_watching();
  }
}

int32_t nve_os_modules_system_env_notify_theme_changed(
    const NveModSystemEnvHostOps* ops, NveSurfaceToken target) {
  auto b = system_env_pool().find(ops);
  if (!b) return NVE_MOD_NULL_HANDLE;
  try {
#if defined(__APPLE__)
    return b->host.notifyThemeChanged(std::nullopt, target);
#else
    (void)target;
    b->host.notify_theme_changed(true);
    return NVE_MOD_OK;
#endif
  } catch (...) {
    return NVE_MOD_INTERNAL_ERROR;
  }
}

int32_t nve_os_modules_system_env_notify_locale_changed(
    const NveModSystemEnvHostOps* ops, NveSurfaceToken target) {
  auto b = system_env_pool().find(ops);
  if (!b) return NVE_MOD_NULL_HANDLE;
  try {
#if defined(__APPLE__)
    return b->host.notifyLocaleChanged(std::nullopt, target);
#else
    (void)target;
    b->host.notify_locale_changed(true);
    return NVE_MOD_OK;
#endif
  } catch (...) {
    return NVE_MOD_INTERNAL_ERROR;
  }
}

const NveModAppSceneHostOps* nve_os_modules_app_scene_create(void) {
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

void nve_os_modules_app_scene_destroy(const NveModAppSceneHostOps* ops) {
#if defined(__APPLE__)
  if (auto b = app_scene_pool().find(ops)) {
    b->host.shutdown();
  }
  app_scene_pool().erase(ops);
#else
  (void)ops;
#endif
}

void nve_os_modules_app_scene_set_event_sink(
    const NveModAppSceneHostOps* ops, NveDirectEventSink sink) {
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
