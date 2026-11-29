#pragma once

#include "NveClipboardApple.h"
#include "NveDesktopMenuApple.hpp"
#include "NveFilesystemApple.h"
#include "NveHapticsApple.h"
#include "NveLinkingApple.h"
#include "NveSecureStoreApple.h"
#include "NveSystemEnvApple.h"

#include <nve/generated/nve_runtime_abi.generated.h>

#include <memory>
#include <optional>
#include <string>

namespace nve::macos {

/// Thin lifecycle owner registering all 7 Apple OS Direct-FFI leaves against `NveRuntimeApi` v8.
class DirectOsModules final {
 public:
  explicit DirectOsModules(std::optional<std::string> clipboard_pasteboard = std::nullopt,
                           bool apply_menu_to_nsapp = true);
  ~DirectOsModules();

  DirectOsModules(const DirectOsModules&) = delete;
  DirectOsModules& operator=(const DirectOsModules&) = delete;

  bool registerAll(const NveRuntimeApi* api) noexcept;
  void unregisterAll() noexcept;

  nve::clipboard::apple::AppleClipboardHost& clipboard() noexcept { return clipboard_; }
  nve::filesystem::apple::AppleFilesystemHost& filesystem() noexcept { return filesystem_; }
  nve::secure_store::apple::AppleSecureStoreHost& secureStore() noexcept { return secure_store_; }
  nve::linking::apple::AppleLinkingHost& linking() noexcept { return linking_; }
  nve::system_env::apple::AppleSystemEnvHost& systemEnv() noexcept { return system_env_; }
  nve::haptics::apple::AppleHapticsHost& haptics() noexcept { return haptics_; }
  nve::desktop_menu::AppleDesktopMenuHost& desktopMenu() noexcept { return desktop_menu_; }

 private:
  nve::clipboard::apple::AppleClipboardHost clipboard_;
  nve::filesystem::apple::AppleFilesystemHost filesystem_;
  nve::secure_store::apple::AppleSecureStoreHost secure_store_;
  nve::linking::apple::AppleLinkingHost linking_;
  nve::system_env::apple::AppleSystemEnvHost system_env_;
  nve::haptics::apple::AppleHapticsHost haptics_;
  nve::desktop_menu::AppleDesktopMenuHost desktop_menu_;

  nve::hybrid::ClipboardHostRegistration clipboard_reg_;
  nve::hybrid::FilesystemHostRegistration filesystem_reg_;
  nve::hybrid::SecureStoreHostRegistration secure_store_reg_;
  nve::hybrid::LinkingHostRegistration linking_reg_;
  nve::hybrid::SystemEnvHostRegistration system_env_reg_;
  nve::hybrid::HapticsHostRegistration haptics_reg_;
  nve::hybrid::DesktopMenuHostRegistration desktop_menu_reg_;
};

}  // namespace nve::macos
