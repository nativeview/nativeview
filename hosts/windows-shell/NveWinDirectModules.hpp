// Thin Direct-First Hybrid FFI OS module lifecycle wiring for `hosts/windows-shell`.
// Zero platform capability logic lives here; every implementation lives in `packages/modules/*/windows/`.
#pragma once

#include <nve/generated/nve_runtime_abi.generated.h>
#include <nve/haptics/unsupported_haptics_host.hpp>
#include <windows/NveAppSceneWin.hpp>
#include <windows/NveClipboardWin.hpp>
#include <windows/NveDesktopMenuWin.hpp>
#include <windows/NveFilesystemWin.hpp>
#include <windows/NveLinkingWin.hpp>
#include <windows/NveSecureStoreWin.hpp>
#include <windows/NveSystemEnvWin.hpp>

namespace nve::win {

/// Owns the 8 Win32 Direct-FFI OS module hosts and their RAII `DirectHostRegistry` registrations.
/// Must outlive every `NveWinHost` / `NveWinHostWindow` / `HostSession` whose attached app may hold ops leases.
class NveWinDirectModules final {
 public:
  NveWinDirectModules() = default;
  ~NveWinDirectModules() noexcept { unregister_all(); }

  NveWinDirectModules(const NveWinDirectModules&) = delete;
  NveWinDirectModules& operator=(const NveWinDirectModules&) = delete;

  bool register_all(const NveRuntimeApi* api, NveDirectRegisterWireBridgeFn wire_reg = nullptr) {
    if (api == nullptr || api->register_host_ops == nullptr) return false;
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    linking_.set_event_sink(sink);
    system_env_.start_watching(sink);
    desktop_menu_.set_event_sink(sink);
    app_scene_.set_event_sink(sink);
    const auto reg = [&](auto& r) { return r.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0; };
    const bool ok = reg(clipboard_reg_) && reg(filesystem_reg_) && reg(secure_store_reg_) &&
                    reg(linking_reg_) && reg(system_env_reg_) && reg(haptics_reg_) &&
                    reg(desktop_menu_reg_) && reg(app_scene_reg_);
    if (!ok) unregister_all();
    return ok;
  }

  void unregister_all() noexcept {
    system_env_.stop_watching();
    linking_.set_event_sink(NveDirectEventSink{nullptr, nullptr});
    desktop_menu_.set_event_sink(NveDirectEventSink{nullptr, nullptr});
    app_scene_.set_event_sink(NveDirectEventSink{nullptr, nullptr});
    app_scene_reg_.unregister();
    desktop_menu_reg_.unregister();
    haptics_reg_.unregister();
    system_env_reg_.unregister();
    linking_reg_.unregister();
    secure_store_reg_.unregister();
    filesystem_reg_.unregister();
    clipboard_reg_.unregister();
  }

  void set_owner_hwnd(void* hwnd) noexcept {
    clipboard_.set_owner_hwnd(hwnd);
    filesystem_.set_owner_hwnd(hwnd);
    linking_.set_owner_hwnd(hwnd);
    system_env_.set_owner_hwnd(hwnd);
    app_scene_.set_owner_hwnd(hwnd);
  }

  [[nodiscard]] clipboard_win::WinClipboardHost& clipboard() noexcept { return clipboard_; }
  [[nodiscard]] filesystem_win::WinFilesystemHost& filesystem() noexcept { return filesystem_; }
  [[nodiscard]] secure_store_win::WinSecureStoreHost& secure_store() noexcept { return secure_store_; }
  [[nodiscard]] linking_win::WinLinkingHost& linking() noexcept { return linking_; }
  [[nodiscard]] system_env_win::WinSystemEnvHost& system_env() noexcept { return system_env_; }
  [[nodiscard]] nve::haptics::UnsupportedHapticsHost& haptics() noexcept { return haptics_; }
  [[nodiscard]] desktop_menu::WinDesktopMenuHost& desktop_menu() noexcept { return desktop_menu_; }
  [[nodiscard]] app_scene::WinAppSceneHost& app_scene() noexcept { return app_scene_; }

 private:
  clipboard_win::WinClipboardHost clipboard_;
  filesystem_win::WinFilesystemHost filesystem_;
  secure_store_win::WinSecureStoreHost secure_store_;
  linking_win::WinLinkingHost linking_;
  system_env_win::WinSystemEnvHost system_env_;
  nve::haptics::UnsupportedHapticsHost haptics_;
  desktop_menu::WinDesktopMenuHost desktop_menu_;
  app_scene::WinAppSceneHost app_scene_;

  hybrid::ClipboardHostRegistration clipboard_reg_{clipboard_};
  hybrid::FilesystemHostRegistration filesystem_reg_{filesystem_};
  hybrid::SecureStoreHostRegistration secure_store_reg_{secure_store_};
  hybrid::LinkingHostRegistration linking_reg_{linking_};
  hybrid::SystemEnvHostRegistration system_env_reg_{system_env_};
  hybrid::HapticsHostRegistration haptics_reg_{haptics_};
  hybrid::DesktopMenuHostRegistration desktop_menu_reg_{desktop_menu_};
  hybrid::AppSceneHostRegistration app_scene_reg_{app_scene_};
};

}  // namespace nve::win
