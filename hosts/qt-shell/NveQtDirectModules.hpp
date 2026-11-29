// Thin Direct-First Hybrid FFI OS module lifecycle wiring for `hosts/qt-shell`.
// Zero platform capability logic lives here; every implementation lives in `packages/modules/*/cxx/qt/`.
#pragma once

#include <nve/generated/nve_runtime_abi.generated.h>
#include <qt/NveClipboardQt.hpp>
#include <qt/NveFilesystemQt.hpp>
#include <qt/NveHapticsQt.hpp>
#include <qt/NveLinkingQt.hpp>
#include <qt/NveSecureStoreQt.hpp>
#include <qt/NveSystemEnvQt.hpp>

class QWidget;

namespace nve::qt {

/// Owns the 6 Qt 6 Direct-FFI OS module hosts and their RAII `DirectHostRegistry` registrations.
/// Must outlive every `QtHost` / `HostSession` whose attached app may hold ops leases.
class NveQtDirectModules final {
 public:
  NveQtDirectModules() = default;
  ~NveQtDirectModules() noexcept { unregister_all(); }

  NveQtDirectModules(const NveQtDirectModules&) = delete;
  NveQtDirectModules& operator=(const NveQtDirectModules&) = delete;

  bool register_all(const NveRuntimeApi* api, NveDirectRegisterWireBridgeFn wire_reg = nullptr) {
    if (api == nullptr || api->register_host_ops == nullptr) return false;
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    linking_.set_event_sink(sink);
    linking_.install_app_event_filter();
    system_env_.start_watching(sink);
    const bool ok =
        clipboard_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        filesystem_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        secure_store_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        linking_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        system_env_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        haptics_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0;
    if (!ok) unregister_all();
    return ok;
  }

  void unregister_all() noexcept {
    system_env_.stop_watching();
    linking_.remove_app_event_filter();
    linking_.set_event_sink(NveDirectEventSink{nullptr, nullptr});
    haptics_reg_.unregister();
    system_env_reg_.unregister();
    linking_reg_.unregister();
    secure_store_reg_.unregister();
    filesystem_reg_.unregister();
    clipboard_reg_.unregister();
  }

  void set_parent_widget(QWidget* parent) noexcept { filesystem_.set_parent_widget(parent); }

  [[nodiscard]] clipboard_qt::QtClipboardHost& clipboard() noexcept { return clipboard_; }
  [[nodiscard]] filesystem_qt::QtFilesystemHost& filesystem() noexcept { return filesystem_; }
  [[nodiscard]] secure_store_qt::QtSecureStoreHost& secure_store() noexcept { return secure_store_; }
  [[nodiscard]] linking_qt::QtLinkingHost& linking() noexcept { return linking_; }
  [[nodiscard]] system_env_qt::QtSystemEnvHost& system_env() noexcept { return system_env_; }
  [[nodiscard]] haptics_qt::QtHapticsHost& haptics() noexcept { return haptics_; }

 private:
  clipboard_qt::QtClipboardHost clipboard_;
  filesystem_qt::QtFilesystemHost filesystem_;
  secure_store_qt::QtSecureStoreHost secure_store_;
  linking_qt::QtLinkingHost linking_;
  system_env_qt::QtSystemEnvHost system_env_;
  haptics_qt::QtHapticsHost haptics_;

  hybrid::ClipboardHostRegistration clipboard_reg_{clipboard_};
  hybrid::FilesystemHostRegistration filesystem_reg_{filesystem_};
  hybrid::SecureStoreHostRegistration secure_store_reg_{secure_store_};
  hybrid::LinkingHostRegistration linking_reg_{linking_};
  hybrid::SystemEnvHostRegistration system_env_reg_{system_env_};
  hybrid::HapticsHostRegistration haptics_reg_{haptics_};
};

}  // namespace nve::qt
