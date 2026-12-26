#include <nv/updater/linux/host.hpp>

#include <atomic>

#if defined(__unix__)
#include <dlfcn.h>
#endif

namespace nv::updater_linux {
namespace {

using DetectOriginFn = uint8_t (*)();
using RegisterBridgeFn = uint64_t (*)(const NvUpdatePlatformBridge*);
using UnregisterBridgeGenFn = bool (*)(uint64_t);

std::atomic<uint64_t> g_bridge_gen{0u};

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
  const uint64_t gen = fn(&bridge);
  if (gen == 0u) return -1;
  g_bridge_gen.store(gen, std::memory_order_release);
  return 0;
}

int32_t unregister_bridge() noexcept {
  const uint64_t gen = g_bridge_gen.exchange(0u, std::memory_order_acq_rel);
  if (gen == 0u) return 0;
  if (auto* fn = resolve_sym<UnregisterBridgeGenFn>("nv_updater_unregister_platform_bridge_gen")) {
    (void)fn(gen);
  }
  return 0;
}

}  // namespace nv::updater_linux

extern "C" void nv_updater_linux_autoregister_anchor() noexcept {}
