#include "nve/os_modules/c_api.h"

#if defined(__APPLE__)
#include <apple/NveClipboardApple.h>
#include <apple/NveHapticsApple.h>
#include <apple/NveSecureStoreApple.h>
#elif defined(_WIN32)
#include <nve/haptics/unsupported_haptics_host.hpp>
#include <windows/NveClipboardWin.hpp>
#include <windows/NveSecureStoreWin.hpp>
#else
#include <linux/NveSecureStoreLinux.hpp>
#include <nve/clipboard/ClipboardHybridSpec.generated.hpp>
#include <nve/haptics/unsupported_haptics_host.hpp>
#endif

#include <memory>
#include <mutex>
#include <optional>
#include <string>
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
using PlatformHapticsHost = nve::haptics::apple::AppleHapticsHost;
using PlatformSecureStoreHost = nve::secure_store::apple::AppleSecureStoreHost;
#elif defined(_WIN32)
using PlatformClipboardHost = nve::clipboard_win::WinClipboardHost;
using PlatformHapticsHost = nve::haptics::UnsupportedHapticsHost;
using PlatformSecureStoreHost = nve::secure_store_win::WinSecureStoreHost;
#else
using PlatformClipboardHost = UnsupportedClipboardHost;
using PlatformHapticsHost = nve::haptics::UnsupportedHapticsHost;
using PlatformSecureStoreHost = nve::secure_store_linux::LinuxSecureStoreHost;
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
  const Ops* insert(std::unique_ptr<Bundle> bundle) {
    const Ops* ptr = bundle->reg.ops();
    std::lock_guard<std::mutex> lock(mu_);
    live_.emplace(ptr, std::move(bundle));
    return ptr;
  }

  void erase(const Ops* ptr) noexcept {
    if (ptr == nullptr) return;
    std::unique_ptr<Bundle> doomed;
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
  std::unordered_map<const Ops*, std::unique_ptr<Bundle>> live_;
};

using ClipboardBundle = OwnedBundle<PlatformClipboardHost, nve::hybrid::ClipboardHostRegistration>;
using HapticsBundle = OwnedBundle<PlatformHapticsHost, nve::hybrid::HapticsHostRegistration>;
using SecureStoreBundle =
    OwnedBundle<PlatformSecureStoreHost, nve::hybrid::SecureStoreHostRegistration>;

OwnedOpsPool<ClipboardBundle, NveModClipboardHostOps>& clipboard_pool() {
  static auto* const pool = new OwnedOpsPool<ClipboardBundle, NveModClipboardHostOps>();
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
    return clipboard_pool().insert(std::make_unique<ClipboardBundle>(std::move(pb_name)));
#else
    (void)name;
    return clipboard_pool().insert(std::make_unique<ClipboardBundle>());
#endif
  } catch (...) {
    return nullptr;
  }
}

void nve_os_modules_clipboard_destroy(const NveModClipboardHostOps* ops) {
  clipboard_pool().erase(ops);
}

const NveModHapticsHostOps* nve_os_modules_haptics_create(void) {
  try {
    return haptics_pool().insert(std::make_unique<HapticsBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nve_os_modules_haptics_destroy(const NveModHapticsHostOps* ops) { haptics_pool().erase(ops); }

const NveModSecureStoreHostOps* nve_os_modules_secure_store_create(void) {
  try {
    return secure_store_pool().insert(std::make_unique<SecureStoreBundle>());
  } catch (...) {
    return nullptr;
  }
}

void nve_os_modules_secure_store_destroy(const NveModSecureStoreHostOps* ops) {
  secure_store_pool().erase(ops);
}

}  // extern "C"
