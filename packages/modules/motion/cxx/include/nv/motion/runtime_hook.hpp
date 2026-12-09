#pragma once

// Header-only C++ helper that installs `DeclarativeMotionTickHook` onto a live `NvRuntimeApi*` +
// `NvRuntimeHandle` via the module-free `NvRuntimeApi::add_tick_hook` C ABI without linking
// `packages/core` or any backend against `packages/modules/motion`.

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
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

template <class SymPtr>
inline InstallDeclarativeHookFn cast_install_fn(SymPtr sym) noexcept {
  InstallDeclarativeHookFn fn = nullptr;
  if (sym != nullptr) {
    static_assert(sizeof(fn) == sizeof(sym), "function pointer size mismatch");
    std::memcpy(&fn, &sym, sizeof(fn));
  }
  return fn;
}

#if defined(_WIN32)
inline std::wstring utf8_to_wide(const char* utf8) {
  if (!utf8 || !*utf8) return {};
  const int needed = ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8, -1, nullptr, 0);
  if (needed <= 1) return {};
  std::wstring out(static_cast<size_t>(needed - 1), L'\0');
  const int written = ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8, -1, out.data(), needed);
  if (written <= 1) return {};
  return out;
}

inline std::wstring read_env_wide(const wchar_t* name) {
  const DWORD needed = ::GetEnvironmentVariableW(name, nullptr, 0);
  if (needed <= 1) return {};
  std::wstring out(static_cast<size_t>(needed - 1), L'\0');
  const DWORD written = ::GetEnvironmentVariableW(name, out.data(), needed);
  if (written == 0 || written >= needed) return {};
  out.resize(written);
  return out;
}
#endif

inline InstallDeclarativeHookFn resolve_uncached(const char* explicit_lib_path) noexcept {
  static constexpr const char* kSymbol = "nv_motion_install_declarative_hook";

#if defined(_WIN32)
  if (!explicit_lib_path || !*explicit_lib_path) {
    if (HMODULE self = ::GetModuleHandleW(nullptr)) {
      if (auto fn = cast_install_fn(::GetProcAddress(self, kSymbol))) return fn;
    }
  }
  const std::wstring candidates[] = {
      utf8_to_wide(explicit_lib_path),
      read_env_wide(L"NV_MOTION_LIB"),
      L"nv_motion.dll",
  };
  for (const std::wstring& wide : candidates) {
    if (wide.empty()) continue;
    HMODULE lib = ::LoadLibraryW(wide.c_str());
    if (!lib) continue;
    if (auto fn = cast_install_fn(::GetProcAddress(lib, kSymbol))) return fn;
    ::FreeLibrary(lib);
  }
  return nullptr;
#else
  if (!explicit_lib_path || !*explicit_lib_path) {
    if (auto fn = cast_install_fn(::dlsym(RTLD_DEFAULT, kSymbol))) return fn;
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
    if (auto fn = cast_install_fn(::dlsym(lib, kSymbol))) return fn;
    ::dlclose(lib);
  }
  return nullptr;
#endif
}

inline InstallDeclarativeHookFn resolve_install_fn(const char* explicit_lib_path = nullptr) noexcept {
  if (explicit_lib_path && *explicit_lib_path) {
    return resolve_uncached(explicit_lib_path);
  }
  static std::atomic<uintptr_t> cached{0u};
  if (const uintptr_t existing = cached.load(std::memory_order_acquire); existing != 0u) {
    InstallDeclarativeHookFn fn = nullptr;
    std::memcpy(&fn, &existing, sizeof(fn));
    return fn;
  }
  const InstallDeclarativeHookFn fn = resolve_uncached(nullptr);
  if (fn != nullptr) {
    uintptr_t bits = 0u;
    std::memcpy(&bits, &fn, sizeof(bits));
    cached.store(bits, std::memory_order_release);
  }
  return fn;
}

}  // namespace detail

/// Installs `DeclarativeMotionTickHook` on `(api, handle)`.
///
/// Validates `api->abi_version` and `api->struct_size` before reading `api->add_tick_hook`.
/// Returns `NV_RUNTIME_OK` (`0`) on success, `NV_RUNTIME_UNSUPPORTED` on pre-v18 vtables,
/// `NV_RUNTIME_NOT_FOUND` if `libnv_motion` is not present, or any error from `api->add_tick_hook`.
inline int32_t install_declarative_hook(
    const NvRuntimeApi* api,
    NvRuntimeHandle handle,
    uint64_t* out_hook_id = nullptr,
    const char* explicit_lib_path = nullptr) noexcept {
  if (!api || !handle) return NV_RUNTIME_INVALID_ARG;
  static constexpr size_t kMinApiSize =
      offsetof(NvRuntimeApi, add_tick_hook) + sizeof(api->add_tick_hook);
  if (api->abi_version < NV_RUNTIME_ABI_VERSION || api->struct_size < kMinApiSize) {
    return NV_RUNTIME_UNSUPPORTED;
  }
  if (!api->add_tick_hook) return NV_RUNTIME_UNSUPPORTED;
  const auto install = detail::resolve_install_fn(explicit_lib_path);
  if (!install) return NV_RUNTIME_NOT_FOUND;
  return install(api, handle, out_hook_id);
}

}  // namespace nv::motion
