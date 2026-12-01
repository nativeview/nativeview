// Thin Direct-First Hybrid FFI OS module lifecycle wiring for `hosts/gtk-shell`.
// Zero platform capability logic lives here; every implementation lives in `packages/modules/*/gtk/`.
#pragma once

#if defined(__APPLE__)
#include <apple/NveClipboardApple.h>
#include <apple/NveHapticsApple.h>
#include <apple/NveSecureStoreApple.h>
#else
#include <gtk/NveClipboardGtk.hpp>
#include <linux/NveSecureStoreLinux.hpp>
#include <nve/haptics/unsupported_haptics_host.hpp>
#endif
#include <gtk/NveDesktopMenuGtk.hpp>
#include <gtk/NveFilesystemGtk.hpp>
#include <gtk/NveLinkingGtk.hpp>
#include <gtk/NveSystemEnvGtk.hpp>
#include <nve/generated/nve_runtime_abi.generated.h>
#include <nve/os_modules/ui_dispatch_gate.hpp>

#include <memory>
#if defined(__APPLE__)
#include <optional>
#include <string>
#include <utility>
#endif

namespace nve::gtk {

/// Owns the 7 GTK4 Direct-FFI OS module hosts and their RAII `DirectHostRegistry` registrations.
/// Uses the canonical Apple clipboard leaf on macOS and `GdkClipboard` on Linux.
/// Must outlive every `NveGtkHost` / `HostSession` whose attached app may hold ops leases.
class NveGtkDirectModules final {
 public:
#if defined(__APPLE__)
  using ClipboardHost = nve::clipboard::apple::AppleClipboardHost;
  using SecureStoreHost = nve::secure_store::apple::AppleSecureStoreHost;
  using HapticsHost = nve::haptics::apple::AppleHapticsHost;

  explicit NveGtkDirectModules(std::optional<std::string> pasteboard_name = std::nullopt)
      : dispatch_gate_(std::make_shared<nve::os_modules::UiDispatchGate>()),
        clipboard_(std::move(pasteboard_name)),
        filesystem_(nullptr, dispatch_gate_),
        linking_(nullptr, dispatch_gate_),
        system_env_(dispatch_gate_),
        desktop_menu_(NveDirectEventSink{nullptr, nullptr}, nullptr, dispatch_gate_) {}
#else
  using ClipboardHost = nve::clipboard_gtk::GtkClipboardHost;
  using SecureStoreHost = nve::secure_store_linux::LinuxSecureStoreHost;
  using HapticsHost = nve::haptics::UnsupportedHapticsHost;

  NveGtkDirectModules()
      : dispatch_gate_(std::make_shared<nve::os_modules::UiDispatchGate>()),
        clipboard_(nullptr, dispatch_gate_),
        filesystem_(nullptr, dispatch_gate_),
        linking_(nullptr, dispatch_gate_),
        system_env_(dispatch_gate_),
        desktop_menu_(NveDirectEventSink{nullptr, nullptr}, nullptr, dispatch_gate_) {}
#endif
  ~NveGtkDirectModules() noexcept { unregister_all(); }

  NveGtkDirectModules(const NveGtkDirectModules&) = delete;
  NveGtkDirectModules& operator=(const NveGtkDirectModules&) = delete;

  bool register_all(const NveRuntimeApi* api, NveDirectRegisterWireBridgeFn wire_reg = nullptr) {
    if (api == nullptr || api->register_host_ops == nullptr) return false;
    dispatch_gate_->reopen();
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    linking_.set_event_sink(sink);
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

  void set_parent_window(GtkWindow* window) noexcept {
    filesystem_.set_parent_window(window);
    linking_.set_parent_window(window);
  }

  [[nodiscard]] ClipboardHost& clipboard() noexcept { return clipboard_; }
  [[nodiscard]] filesystem_gtk::GtkFilesystemHost& filesystem() noexcept { return filesystem_; }
  [[nodiscard]] SecureStoreHost& secure_store() noexcept { return secure_store_; }
  [[nodiscard]] linking_gtk::GtkLinkingHost& linking() noexcept { return linking_; }
  [[nodiscard]] system_env_gtk::GtkSystemEnvHost& system_env() noexcept { return system_env_; }
  [[nodiscard]] HapticsHost& haptics() noexcept { return haptics_; }
  [[nodiscard]] desktop_menu::GtkDesktopMenuHost& desktop_menu() noexcept { return desktop_menu_; }
  [[nodiscard]] std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate() const noexcept {
    return dispatch_gate_;
  }

 private:
  std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate_;
  ClipboardHost clipboard_;
  filesystem_gtk::GtkFilesystemHost filesystem_;
  SecureStoreHost secure_store_;
  linking_gtk::GtkLinkingHost linking_;
  system_env_gtk::GtkSystemEnvHost system_env_;
  HapticsHost haptics_;
  desktop_menu::GtkDesktopMenuHost desktop_menu_;

  hybrid::ClipboardHostRegistration clipboard_reg_{clipboard_};
  hybrid::FilesystemHostRegistration filesystem_reg_{filesystem_};
  hybrid::SecureStoreHostRegistration secure_store_reg_{secure_store_};
  hybrid::LinkingHostRegistration linking_reg_{linking_};
  hybrid::SystemEnvHostRegistration system_env_reg_{system_env_};
  hybrid::HapticsHostRegistration haptics_reg_{haptics_};
  hybrid::DesktopMenuHostRegistration desktop_menu_reg_{desktop_menu_};
};

}  // namespace nve::gtk
