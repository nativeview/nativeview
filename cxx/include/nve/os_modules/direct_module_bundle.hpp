// Shared Direct-FFI OS module registration bundle helper consumed by `gtk-shell`, `qt-shell`,
// and `windows-shell` so each shell avoids repeating the 8-module registration/teardown boilerplate.
#pragma once

#include <nve/generated/nve_runtime_abi.generated.h>

namespace nve::os_modules {

template <class... Regs>
[[nodiscard]] inline bool register_direct_module_regs(
    const NveRuntimeApi* api,
    NveDirectRegisterWireBridgeFn wire_reg,
    Regs&... regs) {
  if (api == nullptr || api->register_host_ops == nullptr) return false;
  return ((regs.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0) &&
          ...);
}

template <class... Regs>
inline void unregister_direct_module_regs(Regs&... regs) noexcept {
  (regs.unregister(), ...);
}

}  // namespace nve::os_modules
