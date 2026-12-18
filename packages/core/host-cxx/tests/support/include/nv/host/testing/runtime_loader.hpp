// Shared test helper: loads `libnv_runtime` from `NV_RUNTIME_LIB` via dlopen/LoadLibrary and
// resolves `nv_runtime_api()` so module C++ client tests can exercise `RuntimeRouterTransport`
// against the live Rust runtime without duplicating dynamic-loader boilerplate.
#pragma once

#include <cstdlib>
#include <optional>
#include <string>
#include <utility>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

#include <nv/host/runtime_session.hpp>

namespace nv::host::testing {

/// RAII handle to a dynamically loaded `libnv_runtime` shared library.
class DynamicRuntime final {
 public:
  DynamicRuntime() noexcept = default;
  DynamicRuntime(const DynamicRuntime&) = delete;
  DynamicRuntime& operator=(const DynamicRuntime&) = delete;

  DynamicRuntime(DynamicRuntime&& other) noexcept
      : lib_(std::exchange(other.lib_, nullptr)), api_(std::exchange(other.api_, nullptr)) {}

  DynamicRuntime& operator=(DynamicRuntime&& other) noexcept {
    if (this != &other) {
      close();
      lib_ = std::exchange(other.lib_, nullptr);
      api_ = std::exchange(other.api_, nullptr);
    }
    return *this;
  }

  ~DynamicRuntime() noexcept { close(); }

  /// Opens `libnv_runtime` from the path in `NV_RUNTIME_LIB` (returns `std::nullopt` when unset).
  [[nodiscard]] static std::optional<DynamicRuntime> open_from_env(
      const char* env_var = "NV_RUNTIME_LIB") noexcept {
    const char* path = std::getenv(env_var);
    if (path == nullptr || path[0] == '\0') return std::nullopt;
    return open(path);
  }

  /// Opens `libnv_runtime` from `path` and validates the `NvRuntimeApi` vtable.
  [[nodiscard]] static std::optional<DynamicRuntime> open(const char* path) noexcept {
    if (path == nullptr || path[0] == '\0') return std::nullopt;
    using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
#if defined(_WIN32)
    HMODULE mod = LoadLibraryA(path);
    if (mod == nullptr) return std::nullopt;
    auto fn = reinterpret_cast<GetIfaceFn>(GetProcAddress(mod, "nv_runtime_get_interface"));
    const NvRuntimeApi* api = fn != nullptr ? fn(NV_RUNTIME_ABI_VERSION) : nullptr;
    if (!RuntimeSession::validate_api(api)) {
      FreeLibrary(mod);
      return std::nullopt;
    }
    return DynamicRuntime(mod, api);
#else
    void* mod = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (mod == nullptr) return std::nullopt;
    auto fn = reinterpret_cast<GetIfaceFn>(dlsym(mod, "nv_runtime_get_interface"));
    const NvRuntimeApi* api = fn != nullptr ? fn(NV_RUNTIME_ABI_VERSION) : nullptr;
    if (!RuntimeSession::validate_api(api)) {
      dlclose(mod);
      return std::nullopt;
    }
    return DynamicRuntime(mod, api);
#endif
  }

  [[nodiscard]] const NvRuntimeApi* api() const noexcept { return api_; }

  [[nodiscard]] std::optional<RuntimeSession> create_session(
      const NvRuntimeConfig& cfg = RuntimeSession::default_config()) const noexcept {
    return RuntimeSession::create(api_, cfg);
  }

 private:
  DynamicRuntime(void* lib, const NvRuntimeApi* api) noexcept : lib_(lib), api_(api) {}

  void close() noexcept {
    if (lib_ != nullptr) {
#if defined(_WIN32)
      FreeLibrary(static_cast<HMODULE>(lib_));
#else
      dlclose(lib_);
#endif
      lib_ = nullptr;
    }
    api_ = nullptr;
  }

  void* lib_ = nullptr;
  const NvRuntimeApi* api_ = nullptr;
};

}  // namespace nv::host::testing
