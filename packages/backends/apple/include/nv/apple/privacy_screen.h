#pragma once

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#if TARGET_OS_IOS
#import <UIKit/UIKit.h>
#endif

NS_ASSUME_NONNULL_BEGIN

#ifdef __cplusplus
namespace nv::apple {

/// Reads a boolean `Info.plist` flag (`NSNumber` bool or `"true"` / `"yes"` / `"1"` string).
bool plist_bool_enabled(NSDictionary *_Nullable info, NSString *key) noexcept;

#if TARGET_OS_IOS
/// Returns `true` when the app-switcher privacy veil is enabled (`NvPrivacyScreen` or programmatic override).
bool privacy_screen_enabled() noexcept;
/// Programmatically enables or disables the privacy veil (clearing active veils when disabled).
void privacy_screen_set_enabled(bool enabled) noexcept;
/// Registers `UIScene` lifecycle observers once (idempotent) for every active `UIWindowScene`.
void privacy_screen_install() noexcept;
/// Covers `scene` (or every connected `UIWindowScene` when `nil`) with an opaque adaptive veil window.
void privacy_screen_show(UIWindowScene *_Nullable scene) noexcept;
/// Removes the privacy veil from `scene` (or all scenes when `nil`).
void privacy_screen_hide(UIWindowScene *_Nullable scene) noexcept;
/// Tears down any veil window associated with a disconnected `UIWindowScene`.
void privacy_screen_disconnect(UIWindowScene *_Nullable scene) noexcept;
#endif

}  // namespace nv::apple
#endif

NS_ASSUME_NONNULL_END
