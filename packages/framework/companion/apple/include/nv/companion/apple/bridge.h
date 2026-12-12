// Apple (macOS AppKit & iOS UIKit) Companion Shell bridge over `nv/companion/api.h`.
//
// Keeps all Companion lifecycle, deep-link / Universal Link routing, frame polling, and
// host-isolated Dev Sheet presentation inside `packages/framework/companion/apple/` so
// `hosts/macos-shell` and `hosts/ios-shell` need only thin opt-in call sites behind
// `NV_ENABLE_COMPANION`.
#pragma once

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#include <nv/companion/api.h>

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Optional host callback invoked to register opt-in view plugins on Companion surface views
/// (such as the secondary host-owned Dev Sheet surface).
typedef void (*NvCompanionAppleRegisterPluginsFn)(void * _Nonnull surface_view,
                                                  void * _Nullable ctx);

/// Returns `true` if `url_utf8` is a canonical Companion URI (`nv://open`, `nv://pair`,
/// `nv://home`, `https://...`, or loopback `http://...` when local dev mode is enabled) and
/// routes (or queues until primary attach) it into `nv_companion_open_url`.
bool nv_companion_apple_open_url_utf8(const char * _Nullable url_utf8);

/// Objective-C convenience wrapper over `nv_companion_apple_open_url_utf8`.
bool nv_companion_apple_open_url(NSString * _Nullable url);

/// Detaches any active WASM guest or `nv://pair` session and returns to `CompanionLauncherApp`.
bool nv_companion_apple_go_home(void);

/// Reloads the active WASM guest or reconnects the active `nv://pair` session.
bool nv_companion_apple_reload(void);

/// Drains queued UI-initiated navigation commands and syncs guest trap state on the owner thread.
int32_t nv_companion_apple_poll(void);

/// Returns `true` when a WASM guest or `nv://pair` session is currently active.
bool nv_companion_apple_is_guest_active(void);

/// Returns `true` when the secondary host-owned Dev Sheet is currently open / presented.
bool nv_companion_apple_is_dev_sheet_open(void);

/// Tears down the Dev Sheet, removes macOS key/menu hooks, detaches primary hooks, and destroys
/// the underlying `NvCompanionHandle`. Safe to call repeatedly.
void nv_companion_apple_teardown(void);

#if TARGET_OS_OSX
/// Binds the primary macOS `NvAppKitSurfaceView` to `CompanionLauncherApp`, registers the
/// `Cmd+Shift+K` shortcut and `Companion` menu bar items, and drains any queued launch URL.
bool nv_companion_apple_macos_attach(void * _Nonnull root_view,
                                     uint32_t surface_id,
                                     NvCompanionAppleRegisterPluginsFn _Nullable register_plugins,
                                     void * _Nullable register_ctx);

/// Opens or closes the secondary host-owned macOS Dev Sheet `NSPanel`.
void nv_companion_apple_macos_toggle_dev_sheet(void);
#else
/// Binds the primary iOS `NvUiKitSurfaceView` to `CompanionLauncherApp` and drains any queued
/// launch URL.
bool nv_companion_apple_ios_attach(void * _Nonnull root_view,
                                   uint32_t surface_id,
                                   void * _Nullable presenting_vc,
                                   NvCompanionAppleRegisterPluginsFn _Nullable register_plugins,
                                   void * _Nullable register_ctx);

/// Handles `UIViewController::motionEnded:withEvent:` shake gestures (`UIEventSubtypeMotionShake`)
/// by toggling the native iOS `UISheetPresentationController` Dev Sheet.
bool nv_companion_apple_ios_handle_motion(int64_t motion_subtype, void * _Nullable presenting_vc);

/// Opens or dismisses the native iOS modal Dev Sheet `UIViewController`.
void nv_companion_apple_ios_toggle_dev_sheet(void * _Nullable presenting_vc);
#endif

#ifdef __cplusplus
}  // extern "C"
#endif
