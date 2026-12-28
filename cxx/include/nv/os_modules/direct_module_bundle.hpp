// Shared Direct-FFI OS module registration bundle helper consumed by `gtk-shell`, `qt-shell`,
// and `windows-shell` so each shell avoids repeating the 8-module registration/teardown boilerplate.
#pragma once

#include <nv/generated/nv_runtime_abi.generated.h>
#include <optional>

namespace nv::os_modules {

// Optional desktop providers can start OS monitors as soon as they are constructed.
// Bind their lifetime to the generated registration, after the event sink is known.
template <class Registration, auto Create>
class ProviderBinding final {
 public:
  void set_event_sink(NvDirectEventSink sink) noexcept { sink_ = sink; }
  int32_t register_with(NvDirectRegisterOpsFn reg, NvDirectUnregisterOpsFn unreg,
                        NvDirectRegisterWireBridgeFn wire) noexcept {
    unregister();
    try {
      provider_ = Create(sink_);
      if (!provider_) return NV_MOD_OK;
      registration_.emplace(*provider_);
      const auto status = registration_->register_with(reg, unreg, wire);
      if (status < 0) unregister();
      return status;
    } catch (...) {
      unregister();
      return NV_MOD_INTERNAL_ERROR;
    }
  }
  void unregister() noexcept {
    registration_.reset();
    provider_.reset();
  }

 private:
  NvDirectEventSink sink_{};
  decltype(Create(sink_)) provider_;
  std::optional<Registration> registration_;
};

template <class... Regs>
[[nodiscard]] inline bool register_direct_module_regs(
    const NvRuntimeApi* api,
    NvDirectRegisterWireBridgeFn wire_reg,
    Regs&... regs) {
  if (api == nullptr || api->register_host_ops == nullptr) return false;
  return ((regs.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0) &&
          ...);
}

template <class... Regs>
inline void unregister_direct_module_regs(Regs&... regs) noexcept {
  (regs.unregister(), ...);
}

}  // namespace nv::os_modules
