// Shared OS-unified Direct-FFI module bundle for Win32/portable Windows hosts.
#pragma once

#include <nv_host_modules.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/haptics/windows/host.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <nv/app_scene/windows/host.hpp>
#include <nv/clipboard/windows/host.hpp>
#include <nv/desktop_menu/windows/host.hpp>
#include <nv/filesystem/windows/host.hpp>
#include <nv/linking/windows/host.hpp>
#include <nv/secure_store/windows/host.hpp>
#include <nv/system_env/windows/host.hpp>

namespace nv::os_modules {

/// Owns the 8 Windows Direct-FFI OS module hosts and their RAII `DirectHostRegistry` registrations.
class WinDirectModulesBundle {
 public:
  WinDirectModulesBundle() = default;
  ~WinDirectModulesBundle() noexcept { unregister_all(); }
  WinDirectModulesBundle(const WinDirectModulesBundle&) = delete;
  WinDirectModulesBundle& operator=(const WinDirectModulesBundle&) = delete;

  bool register_all(const NvRuntimeApi* api, NvDirectRegisterWireBridgeFn wire_reg = nullptr) {
    return StandardDirectBundleOps::register_all(*this, api, wire_reg, []() noexcept {}, []() noexcept {});
  }

  void unregister_all() noexcept {
    StandardDirectBundleOps::unregister_all(*this, []() noexcept {});
  }

  void set_owner_hwnd(void* hwnd) noexcept {
    filesystem_.set_owner_hwnd(hwnd);
    app_scene_.set_owner_hwnd(hwnd);
  }

  [[nodiscard]] clipboard_win::WinClipboardHost& clipboard() noexcept { return clipboard_; }
  [[nodiscard]] filesystem_win::WinFilesystemHost& filesystem() noexcept { return filesystem_; }
  [[nodiscard]] secure_store_win::WinSecureStoreHost& secure_store() noexcept {
    return secure_store_;
  }
  [[nodiscard]] linking_win::WinLinkingHost& linking() noexcept { return linking_; }
  [[nodiscard]] system_env_win::WinSystemEnvHost& system_env() noexcept { return system_env_; }
  [[nodiscard]] haptics_win::WinHapticsHost& haptics() noexcept { return haptics_; }
  [[nodiscard]] desktop_menu::WinDesktopMenuHost& desktop_menu() noexcept { return desktop_menu_; }
  [[nodiscard]] app_scene::WinAppSceneHost& app_scene() noexcept { return app_scene_; }
  [[nodiscard]] auto* camera_core() noexcept { return optional_modules_.camera_core(); }
  [[nodiscard]] nv::host_modules::OptionalDirectModules& optional_modules() noexcept {
    return optional_modules_;
  }

 private:
  friend struct StandardDirectBundleOps;
  clipboard_win::WinClipboardHost clipboard_;
  filesystem_win::WinFilesystemHost filesystem_;
  secure_store_win::WinSecureStoreHost secure_store_;
  linking_win::WinLinkingHost linking_;
  system_env_win::WinSystemEnvHost system_env_;
  haptics_win::WinHapticsHost haptics_;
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
  nv::host_modules::OptionalDirectModules optional_modules_{};
};

}  // namespace nv::os_modules
