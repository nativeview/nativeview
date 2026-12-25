#include <nv/updater/linux/host.hpp>

#if defined(__unix__)
#include <dlfcn.h>
#endif

namespace nv::updater_linux {
namespace {

using DetectOriginFn = uint8_t (*)();
using RegisterBridgeFn = int32_t (*)(const NvUpdatePlatformBridge*);
using UnregisterBridgeFn = int32_t (*)();

template <typename Fn>
Fn resolve_sym(const char* name) noexcept {
#if defined(__unix__)
  return reinterpret_cast<Fn>(dlsym(RTLD_DEFAULT, name));
#else
  (void)name;
  return nullptr;
#endif
}

int32_t linux_check_store_update(void* /*ctx*/) {
  const uint8_t origin = detect_origin();
  return (origin == 10u || origin == 11u || origin == 13u) ? 0 : -1;
}

}  // namespace

uint8_t detect_origin() noexcept {
  if (auto* fn = resolve_sym<DetectOriginFn>("nv_updater_detect_install_origin")) {
    return fn();
  }
  return 0u;
}

int32_t register_bridge() noexcept {
  auto* fn = resolve_sym<RegisterBridgeFn>("nv_updater_register_platform_bridge");
  if (fn == nullptr) return 0;
  NvUpdatePlatformBridge bridge{};
  bridge.check_store_update = &linux_check_store_update;
  return fn(&bridge);
}

int32_t unregister_bridge() noexcept {
  auto* fn = resolve_sym<UnregisterBridgeFn>("nv_updater_unregister_platform_bridge");
  return fn != nullptr ? fn() : 0;
}

}  // namespace nv::updater_linux

extern "C" void nv_updater_linux_autoregister_anchor() noexcept {}
