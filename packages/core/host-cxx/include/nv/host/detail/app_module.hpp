// Move-only RAII wrapper over a shared ref-counted `NvModuleHandle` (`module_load` /
// `module_from_interface` / `module_reload` / `module_destroy`), enabling N surfaces to share
// one loaded app `cdylib` and execute atomic multi-surface Tier-2 hot-reload
// (`[INV:multi-surface-shared-dylib]`).
#pragma once

#include "../runtime_session.hpp"

#include <optional>
#include <span>
#include <string_view>
#include <utility>

namespace nv::host {

class AppModule final {
 public:
  [[nodiscard]] static std::optional<AppModule> load(const NvRuntimeApi* api,
                                                     std::string_view utf8_path) noexcept {
    if (!RuntimeSession::validate_api(api) || api->module_load == nullptr || utf8_path.empty()) {
      return std::nullopt;
    }
    NvModuleHandle handle = api->module_load(str_slice(utf8_path));
    if (handle == nullptr) return std::nullopt;
    return AppModule(api, handle);
  }

  [[nodiscard]] static std::optional<AppModule> from_interface(const NvRuntimeApi* api,
                                                               NvGetInterfaceFn get_iface) noexcept {
    if (!RuntimeSession::validate_api(api) || api->module_from_interface == nullptr || get_iface == nullptr) {
      return std::nullopt;
    }
    NvModuleHandle handle = api->module_from_interface(get_iface);
    if (handle == nullptr) return std::nullopt;
    return AppModule(api, handle);
  }

  AppModule() noexcept = default;
  AppModule(const AppModule&) = delete;
  AppModule& operator=(const AppModule&) = delete;

  AppModule(AppModule&& other) noexcept
      : api_(std::exchange(other.api_, nullptr)), handle_(std::exchange(other.handle_, nullptr)) {}

  AppModule& operator=(AppModule&& other) noexcept {
    if (this != &other) {
      reset();
      api_ = std::exchange(other.api_, nullptr);
      handle_ = std::exchange(other.handle_, nullptr);
    }
    return *this;
  }

  ~AppModule() noexcept { reset(); }

  void reset() noexcept {
    if (api_ != nullptr && handle_ != nullptr && api_->module_destroy != nullptr) {
      api_->module_destroy(handle_);
    }
    api_ = nullptr;
    handle_ = nullptr;
  }

  [[nodiscard]] bool valid() const noexcept { return api_ != nullptr && handle_ != nullptr; }
  [[nodiscard]] NvModuleHandle handle() const noexcept { return handle_; }

  [[nodiscard]] NvRuntimeStatus reload(std::string_view new_utf8_path, bool carry_state = true, std::span<const uint8_t> place_remap = {}) noexcept {
    if (!valid() || api_->module_reload == nullptr) return NV_RUNTIME_INVALID_ARG;
    const NvBufferSlice remap{place_remap.empty() ? nullptr : place_remap.data(), place_remap.size()};
    return static_cast<NvRuntimeStatus>(api_->module_reload(handle_, str_slice(new_utf8_path), carry_state ? 1u : 0u, remap));
  }

 private:
  AppModule(const NvRuntimeApi* api, NvModuleHandle handle) noexcept : api_(api), handle_(handle) {}

  const NvRuntimeApi* api_ = nullptr;
  NvModuleHandle handle_ = nullptr;
};

}  // namespace nv::host
