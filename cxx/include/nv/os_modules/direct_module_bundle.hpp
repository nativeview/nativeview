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

/// Shared lifecycle driver for standard 8-module desktop Direct-FFI bundles (`GtkDirectModulesBundle`,
/// `QtDirectModulesBundle`, `WinDirectModulesBundle`).
struct StandardDirectBundleOps {
  template <class Bundle, class PreSinksHook, class PostSinksHook>
  [[nodiscard]] static bool register_all(
      Bundle& b,
      const NvRuntimeApi* api,
      NvDirectRegisterWireBridgeFn wire_reg,
      PreSinksHook&& pre_sinks,
      PostSinksHook&& post_sinks) {
    if (api == nullptr || api->register_host_ops == nullptr) return false;
    pre_sinks();
    const NvDirectEventSink sink{nullptr, api->direct_event_emit};
    b.linking_.set_event_sink(sink);
    b.system_env_.start_watching(sink);
    b.desktop_menu_.set_event_sink(sink);
    b.app_scene_.set_event_sink(sink);
    b.optional_modules_.set_event_sink(sink);
    post_sinks();
    const bool ok = register_direct_module_regs(
        api, wire_reg, b.clipboard_reg_, b.filesystem_reg_, b.secure_store_reg_, b.linking_reg_,
        b.system_env_reg_, b.haptics_reg_, b.desktop_menu_reg_, b.app_scene_reg_,
        b.optional_modules_);
    if (!ok) {
      b.unregister_all();
      return false;
    }
    b.optional_modules_.activate_sinks(sink);
    return true;
  }

  template <class Bundle, class PreStopHook>
  static void unregister_all(Bundle& b, PreStopHook&& pre_stop) noexcept {
    pre_stop();
    b.system_env_.stop_watching();
    b.linking_.set_event_sink({nullptr, nullptr});
    b.desktop_menu_.set_event_sink({nullptr, nullptr});
    b.app_scene_.set_event_sink({nullptr, nullptr});
    b.optional_modules_.set_event_sink({nullptr, nullptr});
    unregister_direct_module_regs(
        b.optional_modules_, b.app_scene_reg_, b.desktop_menu_reg_, b.haptics_reg_,
        b.system_env_reg_, b.linking_reg_, b.secure_store_reg_, b.filesystem_reg_,
        b.clipboard_reg_);
  }
};

}  // namespace nv::os_modules
