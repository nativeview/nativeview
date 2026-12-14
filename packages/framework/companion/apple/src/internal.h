#pragma once

#import <nv/companion/apple/bridge.h>
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>

#include <atomic>
#include <cstdint>
#include <string>
#include <vector>

namespace nv::companion::apple {

inline constexpr uint32_t kDevSheetSurfaceId = NV_COMPANION_APPLE_DEV_SHEET_SURFACE_ID;

struct BridgeState {
  NvCompanion *handle = nullptr;
  __weak NvAppleComponentViewBase *primary_view = nil;
  __weak NvAppleComponentHost *primary_host = nil;
  uint32_t primary_surface_id = 1u;
  /// `-1` = unresolved, `0` = disabled, `1` = enabled. Atomic for lock-free off-main-thread reads.
  std::atomic<int8_t> allow_local_dev{-1};
  bool primary_attached = false;
  bool polling = false;
  NvCompanionAppleRegisterPluginsFn register_plugins = nullptr;
  void *register_ctx = nullptr;
  std::vector<std::string> pending_urls;
};

BridgeState &state() noexcept;

/// Ensures `state().handle` exists (creating it with the Apple App Support data root if needed).
bool ensure_companion_created() noexcept;

/// Logs the thread-local Companion error string for a failing `nv_companion_*` call.
void log_companion_error(const char *op, int32_t status) noexcept;

/// Invokes `nv_companion_poll` safely and schedules a primary frame when `notify_primary` is true.
int32_t poll_and_sync(bool notify_primary) noexcept;

/// Drains any cold-launch URLs queued before `attach` completed.
void drain_pending_urls() noexcept;

/// Hooks `onBeforeFrame` / `onAfterFrame` on the primary host and triggers initial render.
bool bind_primary_surface(NvAppleComponentViewBase *root_view,
                          uint32_t surface_id,
                          NvCompanionAppleRegisterPluginsFn register_plugins,
                          void *register_ctx) noexcept;

#if TARGET_OS_OSX
void macos_install_shortcuts_and_menu() noexcept;
void macos_teardown_dev_sheet_and_hooks() noexcept;
bool macos_is_dev_sheet_open() noexcept;
void macos_sync_menu_state() noexcept;
#else
void ios_set_presenting_vc(void *presenting_vc) noexcept;
void ios_teardown_dev_sheet() noexcept;
bool ios_is_dev_sheet_open() noexcept;
#endif

}  // namespace nv::companion::apple
