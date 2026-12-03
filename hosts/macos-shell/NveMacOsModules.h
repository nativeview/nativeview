#pragma once

#include "NveAppSceneApple.hpp"
#include "NveClipboardApple.h"
#include "NveDesktopMenuApple.hpp"
#include "NveFilesystemApple.h"
#include "NveHapticsApple.h"
#include "NveLinkingApple.h"
#include "NveSecureStoreApple.h"
#include "NveSystemEnvApple.h"

#include <nve_host_modules.generated.h>
#include <nve/generated/nve_runtime_abi.generated.h>
#include <nve/host/launch_options.hpp>

#include <optional>
#include <string>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#endif

namespace nve::macos {

/// Thin lifecycle owner registering Apple OS Direct-FFI leaves against `NveRuntimeApi` v8.
class DirectOsModules final {
 public:
  explicit DirectOsModules(std::optional<std::string> clipboard_pasteboard = std::nullopt,
                           bool apply_menu_to_nsapp = true);
  ~DirectOsModules();
  DirectOsModules(const DirectOsModules&) = delete;
  DirectOsModules& operator=(const DirectOsModules&) = delete;

  bool registerAll(const NveRuntimeApi* api) noexcept;
  void unregisterAll() noexcept;

  auto& clipboard() noexcept { return clipboard_; }
  auto& filesystem() noexcept { return filesystem_; }
  auto& secureStore() noexcept { return secure_store_; }
  auto& linking() noexcept { return linking_; }
  auto& systemEnv() noexcept { return system_env_; }
  auto& haptics() noexcept { return haptics_; }
  auto& desktopMenu() noexcept { return desktop_menu_; }
  auto& appScene() noexcept { return app_scene_; }
  auto* cameraCore() noexcept { return optional_modules_.camera_core(); }
  auto& optionalModules() noexcept { return optional_modules_; }

  /// Resolves a `desktop-menu` status-item `tray_id` to its live top-left anchor & handle.
  [[nodiscard]] std::optional<nve::app_scene::StatusItemAnchor> resolveStatusItemAnchor(
      uint32_t tray_id);

 private:
  nve::clipboard::apple::AppleClipboardHost clipboard_;
  nve::filesystem::apple::AppleFilesystemHost filesystem_;
  nve::secure_store::apple::AppleSecureStoreHost secure_store_;
  nve::linking::apple::AppleLinkingHost linking_;
  nve::system_env::apple::AppleSystemEnvHost system_env_;
  nve::haptics::apple::AppleHapticsHost haptics_;
  nve::desktop_menu::AppleDesktopMenuHost desktop_menu_;
  nve::app_scene::AppleAppSceneHost app_scene_;
  nve::hybrid::ClipboardHostRegistration clipboard_reg_{clipboard_};
  nve::hybrid::FilesystemHostRegistration filesystem_reg_{filesystem_};
  nve::hybrid::SecureStoreHostRegistration secure_store_reg_{secure_store_};
  nve::hybrid::LinkingHostRegistration linking_reg_{linking_};
  nve::hybrid::SystemEnvHostRegistration system_env_reg_{system_env_};
  nve::hybrid::HapticsHostRegistration haptics_reg_{haptics_};
  nve::hybrid::DesktopMenuHostRegistration desktop_menu_reg_{desktop_menu_};
  nve::hybrid::AppSceneHostRegistration app_scene_reg_{app_scene_};
  nve::host_modules::OptionalDirectModules optional_modules_{};
};

#ifdef __OBJC__
/// Applies `.app` bundle dylib auto-discovery (`Frameworks/libnve_app.dylib`) and `Info.plist`
/// defaults (`CFBundleDisplayName`/`CFBundleName`, `NvePresence`, `NveWindowWidth`,
/// `NveWindowHeight`) for any options not explicitly set on the command line.
void apply_bundle_defaults(nve::host::LaunchOptions& opts,
                           NSDictionary<NSString*, id>* info,
                           NSString* frameworks_dir,
                           bool is_app_bundle,
                           NSString* __strong* out_title);

void apply_main_bundle_defaults(nve::host::LaunchOptions& opts,
                                NSString* __strong* out_title);
#endif

}  // namespace nve::macos
