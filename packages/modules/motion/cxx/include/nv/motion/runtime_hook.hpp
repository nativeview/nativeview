#pragma once

// Header-only C++ helper that installs `DeclarativeMotionTickHook` onto a live `NvRuntimeApi*` +
// `NvRuntimeHandle` via the module-free `NvRuntimeApi::add_tick_hook` C ABI without linking
// `packages/core` or any backend against `packages/modules/motion`.

#include <cstdint>
#include <cstdlib>
#include <string>

#include "nv/generated/nv_runtime_abi.generated.h"

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace nv::motion {

using InstallDeclarativeHookFn =
    int32_t (*)(const NvRuntimeApi*, NvRuntimeHandle, uint64_t*);

namespace detail {

inline InstallDeclarativeHookFn resolve_install_fn(const char* explicit_lib_path = nullptr) noexcept {
  static constexpr const char* kSymbol = "nv_motion_install_declarative_hook";

#if defined(_WIN32)
  if (!explicit_lib_path || !*explicit_lib_path) {
    if (HMODULE self = ::GetModuleHandleW(nullptr)) {
      if (auto* sym = reinterpret_cast<InstallDeclarativeHookFn>(::GetProcAddress(self, kSymbol))) {
        return sym;
      }
    }
  }
  const char* env_path = std::getenv("NV_MOTION_LIB");
  const char* candidates[] = {
      explicit_lib_path,
      env_path,
      "nv_motion.dll",
  };
  for (const char* path : candidates) {
    if (!path || !*path) continue;
    HMODULE lib = ::LoadLibraryA(path);
    if (!lib) continue;
    if (auto* sym = reinterpret_cast<InstallDeclarativeHookFn>(::GetProcAddress(lib, kSymbol))) {
      return sym;
    }
  }
  return nullptr;
#else
  if (!explicit_lib_path || !*explicit_lib_path) {
    if (void* sym = ::dlsym(RTLD_DEFAULT, kSymbol)) {
      return reinterpret_cast<InstallDeclarativeHookFn>(sym);
    }
  }
  const char* env_path = std::getenv("NV_MOTION_LIB");
#if defined(__APPLE__)
  static constexpr const char* kDefaultLib = "libnv_motion.dylib";
#else
  static constexpr const char* kDefaultLib = "libnv_motion.so";
#endif
  const char* candidates[] = {
      explicit_lib_path,
      env_path,
      kDefaultLib,
  };
  for (const char* path : candidates) {
    if (!path || !*path) continue;
    void* lib = ::dlopen(path, RTLD_LAZY | RTLD_LOCAL);
    if (!lib) continue;
    if (void* sym = ::dlsym(lib, kSymbol)) {
      return reinterpret_cast<InstallDeclarativeHookFn>(sym);
    }
  }
  return nullptr;
#endif
}

}  // namespace detail

/// Installs `DeclarativeMotionTickHook` on `(api, handle)`.
///
/// Returns `NV_RUNTIME_OK` (`0`) on success, `NV_RUNTIME_NOT_FOUND` if `libnv_motion` is not
/// present in the process / `NV_MOTION_LIB` / search path, or any error from `api->add_tick_hook`.
inline int32_t install_declarative_hook(
    const NvRuntimeApi* api,
    NvRuntimeHandle handle,
    uint64_t* out_hook_id = nullptr,
    const char* explicit_lib_path = nullptr) noexcept {
  if (!api || !handle) return NV_RUNTIME_INVALID_ARG;
  if (!api->add_tick_hook) return NV_RUNTIME_UNSUPPORTED;
  const auto install = detail::resolve_install_fn(explicit_lib_path);
  if (!install) return NV_RUNTIME_NOT_FOUND;
  return install(api, handle, out_hook_id);
}

}  // namespace nv::motion
