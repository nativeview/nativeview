// Thin Direct-First Hybrid FFI OS module lifecycle wiring for `hosts/qt-shell`.
// Zero platform capability logic lives here; every implementation lives in `packages/modules/*/qt/`.
#pragma once

#include <nve/generated/nve_runtime_abi.generated.h>
#include <nve/os_modules/ui_dispatch_gate.hpp>
#if defined(__APPLE__)
#include <apple/NveClipboardApple.h>
#elif defined(_WIN32)
#include <windows/NveClipboardWin.hpp>
#else
#include <qt/NveClipboardQt.hpp>
#endif
#include <qt/NveDesktopMenuQt.hpp>
#include <qt/NveFilesystemQt.hpp>
#include <qt/NveHapticsQt.hpp>
#include <qt/NveLinkingQt.hpp>
#include <qt/NveSecureStoreQt.hpp>
#include <qt/NveSystemEnvQt.hpp>

#include <memory>
#if defined(__APPLE__)
#include <optional>
#include <string>
#include <utility>
#endif

class QWidget;

namespace nve::qt {

/// Owns the 7 Qt 6 Direct-FFI OS module hosts and their RAII `DirectHostRegistry` registrations.
/// Uses OS-native clipboard leaves on macOS (`AppleClipboardHost`) and Windows (`WinClipboardHost`),
/// and `QClipboard` on Linux.
/// Must outlive every `QtHost` / `HostSession` whose attached app may hold ops leases.
class NveQtDirectModules final {
 public:
#if defined(__APPLE__)
  using ClipboardHost = nve::clipboard::apple::AppleClipboardHost;
  explicit NveQtDirectModules(std::optional<std::string> pasteboard_name = std::nullopt)
      : clipboard_(std::move(pasteboard_name)) {}
#elif defined(_WIN32)
  using ClipboardHost = nve::clipboard_win::WinClipboardHost;
  NveQtDirectModules() = default;
#else
  using ClipboardHost = nve::clipboard_qt::QtClipboardHost;
  NveQtDirectModules() : clipboard_(dispatch_gate_) {}
#endif
  ~NveQtDirectModules() noexcept { unregister_all(); }

  NveQtDirectModules(const NveQtDirectModules&) = delete;
  NveQtDirectModules& operator=(const NveQtDirectModules&) = delete;

  bool register_all(const NveRuntimeApi* api, NveDirectRegisterWireBridgeFn wire_reg = nullptr) {
    if (api == nullptr || api->register_host_ops == nullptr) return false;
    dispatch_gate_->reopen();
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    linking_.set_event_sink(sink);
    linking_.install_app_event_filter();
    system_env_.start_watching(sink);
    desktop_menu_.set_event_sink(sink);
    const bool ok =
        clipboard_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        filesystem_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        secure_store_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        linking_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        system_env_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        haptics_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0 &&
        desktop_menu_reg_.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0;
    if (!ok) unregister_all();
    return ok;
  }

  void unregister_all() noexcept {
    // Signal blocked off-thread UI hops to abort with `NVE_MOD_CANCELLED` BEFORE
    // `unregister_host_ops()` waits for active leases to drain.
    dispatch_gate_->close();
    system_env_.stop_watching();
    linking_.remove_app_event_filter();
    linking_.set_event_sink(NveDirectEventSink{nullptr, nullptr});
    desktop_menu_.set_event_sink(NveDirectEventSink{nullptr, nullptr});
    desktop_menu_reg_.unregister();
    haptics_reg_.unregister();
    system_env_reg_.unregister();
    linking_reg_.unregister();
    secure_store_reg_.unregister();
    filesystem_reg_.unregister();
    clipboard_reg_.unregister();
  }

  void set_parent_widget(QWidget* parent) noexcept { filesystem_.set_parent_widget(parent); }

  [[nodiscard]] ClipboardHost& clipboard() noexcept { return clipboard_; }
  [[nodiscard]] filesystem_qt::QtFilesystemHost& filesystem() noexcept { return filesystem_; }
  [[nodiscard]] secure_store_qt::QtSecureStoreHost& secure_store() noexcept { return secure_store_; }
  [[nodiscard]] linking_qt::QtLinkingHost& linking() noexcept { return linking_; }
  [[nodiscard]] system_env_qt::QtSystemEnvHost& system_env() noexcept { return system_env_; }
  [[nodiscard]] haptics_qt::QtHapticsHost& haptics() noexcept { return haptics_; }
  [[nodiscard]] desktop_menu::QtDesktopMenuHost& desktop_menu() noexcept { return desktop_menu_; }
  [[nodiscard]] std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate() const noexcept {
    return dispatch_gate_;
  }

 private:
  std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate_{
      std::make_shared<nve::os_modules::UiDispatchGate>()};
  ClipboardHost clipboard_;
  filesystem_qt::QtFilesystemHost filesystem_{nullptr, dispatch_gate_};
  secure_store_qt::QtSecureStoreHost secure_store_;
  linking_qt::QtLinkingHost linking_{dispatch_gate_};
  system_env_qt::QtSystemEnvHost system_env_{dispatch_gate_};
  haptics_qt::QtHapticsHost haptics_;
  desktop_menu::QtDesktopMenuHost desktop_menu_{NveDirectEventSink{nullptr, nullptr}, dispatch_gate_};

  hybrid::ClipboardHostRegistration clipboard_reg_{clipboard_};
  hybrid::FilesystemHostRegistration filesystem_reg_{filesystem_};
  hybrid::SecureStoreHostRegistration secure_store_reg_{secure_store_};
  hybrid::LinkingHostRegistration linking_reg_{linking_};
  hybrid::SystemEnvHostRegistration system_env_reg_{system_env_};
  hybrid::HapticsHostRegistration haptics_reg_{haptics_};
  hybrid::DesktopMenuHostRegistration desktop_menu_reg_{desktop_menu_};
};

}  // namespace nve::qt
