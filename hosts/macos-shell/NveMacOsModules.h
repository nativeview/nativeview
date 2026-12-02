#pragma once

#include "NveAppSceneApple.hpp"
#include "NveClipboardApple.h"
#include "NveDesktopMenuApple.hpp"
#include "NveFilesystemApple.h"
#include "NveHapticsApple.h"
#include "NveLinkingApple.h"
#include "NveSecureStoreApple.h"
#include "NveSystemEnvApple.h"
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
#include "NveVideoApple.h"
#include "NveWebViewApple.h"
#endif

#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
#include "NveAppleCameraHost.hpp"
#endif

#include <nve/generated/nve_runtime_abi.generated.h>

#include <optional>
#include <string>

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
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
  auto& video() noexcept { return video_; }
  auto& webview() noexcept { return webview_; }
#endif
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
  NveCameraAppleCore* cameraCore() noexcept { return camera_reg_.core(); }
#endif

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
#if defined(NVE_ENABLE_NATIVE_VIEWS) && NVE_ENABLE_NATIVE_VIEWS
  nve::video::apple::AppleVideoHost video_;
  nve::hybrid::VideoHostRegistration video_reg_{video_};
  nve::webview::apple::AppleWebViewHost webview_;
  nve::hybrid::WebViewHostRegistration webview_reg_{webview_};
#endif
#if defined(NVE_ENABLE_CAMERA) && NVE_ENABLE_CAMERA
  nve::camera::apple::AppleCameraRegistration camera_reg_;
#endif
};

}  // namespace nve::macos
