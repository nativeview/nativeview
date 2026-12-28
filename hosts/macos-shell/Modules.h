#pragma once

#include <nv/app_scene/apple/host.hpp>
#include <nv/clipboard/apple/host.h>
#include <nv/desktop_menu/apple/host.hpp>
#include <nv/filesystem/apple/host.h>
#include <nv/haptics/apple/host.h>
#include <nv/linking/apple/host.h>
#include <nv/secure_store/apple/host.h>
#include <nv/system_env/apple/host.h>
#ifdef __OBJC__
#import <nv/apple/frame0_cache.h>
#endif

#include <nv_host_modules.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/launch_options.hpp>
#include <nv/os_modules/apple_splash_hooks.hpp>

#include <optional>
#include <string>

#ifdef __OBJC__
#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>
@class NvAppKitSurfaceView;
#endif

namespace nv::macos {

/// Thin lifecycle owner registering Apple OS Direct-FFI leaves against `NvRuntimeApi` v8.
class DirectOsModules final {
 public:
  explicit DirectOsModules(std::optional<std::string> clipboard_pasteboard = std::nullopt,
                           bool apply_menu_to_nsapp = true);
  ~DirectOsModules();
  DirectOsModules(const DirectOsModules&) = delete;
  DirectOsModules& operator=(const DirectOsModules&) = delete;

  bool registerAll(const NvRuntimeApi* api) noexcept;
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
  [[nodiscard]] std::optional<nv::app_scene::StatusItemAnchor> resolveStatusItemAnchor(
      uint32_t tray_id);

 private:
  nv::clipboard::apple::AppleClipboardHost clipboard_;
  nv::filesystem::apple::AppleFilesystemHost filesystem_;
  nv::secure_store::apple::AppleSecureStoreHost secure_store_;
  nv::linking::apple::AppleLinkingHost linking_;
  nv::system_env::apple::AppleSystemEnvHost system_env_;
  nv::haptics::apple::AppleHapticsHost haptics_;
  nv::desktop_menu::AppleDesktopMenuHost desktop_menu_;
  nv::app_scene::AppleAppSceneHost app_scene_;
  nv::hybrid::ClipboardHostRegistration clipboard_reg_{clipboard_};
  nv::hybrid::FilesystemHostRegistration filesystem_reg_{filesystem_};
  nv::hybrid::SecureStoreHostRegistration secure_store_reg_{secure_store_};
  nv::hybrid::LinkingHostRegistration linking_reg_{linking_};
  nv::hybrid::SystemEnvHostRegistration system_env_reg_{system_env_};
  nv::hybrid::HapticsHostRegistration haptics_reg_{haptics_};
  nv::hybrid::DesktopMenuHostRegistration desktop_menu_reg_{desktop_menu_};
  nv::hybrid::AppSceneHostRegistration app_scene_reg_{app_scene_};
  nv::host_modules::OptionalDirectModules optional_modules_{};
};

#ifdef __OBJC__
/// Applies `.app` bundle dylib auto-discovery (`Frameworks/libnv_app.dylib`), default Frame-0 cache
/// path (`Library/Caches/<bundle-id>/frame0.nv02`), and `Info.plist` defaults
/// (`CFBundleDisplayName`/`CFBundleName`, `NvPresence`, `NvWindowWidth`, `NvWindowHeight`) for any
/// options not explicitly set on the command line.
void apply_bundle_defaults(nv::host::LaunchOptions& opts,
                           NSDictionary<NSString*, id>* info,
                           NSString* frameworks_dir,
                           bool is_app_bundle,
                           NSString* __strong* out_title);

void apply_main_bundle_defaults(nv::host::LaunchOptions& opts,
                                NSString* __strong* out_title);

/// Returns `YES` when `appearance` resolves to dark Aqua.
BOOL appearance_is_dark(NSAppearance* appearance) noexcept;
/// Look of a first window, with the user's text size and the direction AppKit lays out in. Before
/// `NSApp` exists the direction is what AppKit will choose, from the app's localization and the
/// right-to-left defaults.
nv::apple::Frame0Look first_window_look(CGSize size, CGFloat scale, bool dark) noexcept;
/// Attaches `module`, statically linked `static_symbol`, or `fallback_iface` onto `root_view`,
/// applying `launch_props` BEFORE the single frame-1 render so the app renders frame 1 once.
BOOL attach_surface_with_props(NvAppKitSurfaceView* root_view,
                               const NvRuntimeApi* api,
                               NvModuleHandle module,
                               uint32_t surface_id,
                               NSString* surface_key,
                               NSData* initial_props,
                               NSDictionary<NSString*, id>* launch_props,
                               NSString* static_symbol,
                               NvGetInterfaceFn fallback_iface,
                               BOOL* out_props_rejected,
                               NSError** out_error);
#endif

using nv::os_modules::apple_splash::attach_splash_window;
using nv::os_modules::apple_splash::notify_splash_first_frame;

}  // namespace nv::macos
