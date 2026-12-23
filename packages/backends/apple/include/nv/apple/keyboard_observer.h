#pragma once

#import <nv/apple/support.h>

#include <cstdint>

@class NvAppleComponentHost;

namespace nv::apple {

/// Input geometry for computing docked soft-keyboard overlap in host-view coordinates.
struct KeyboardGeometryInput {
  CGRect view_bounds{};
  CGRect kb_frame_in_view{};
  bool is_hide{false};
  double animation_duration_s{0.0};
  bool interactive_dismiss{true};
};

/// Canonical 8-byte `KeyboardInsets` payload fields derived from `KeyboardGeometryInput`.
struct KeyboardGeometryResult {
  float height{0.0f};
  uint16_t animation_duration_ms{0u};
  uint16_t flags{0u};
};

/// Computes docked soft-keyboard overlap in view-local logical points, rejecting undocked /
/// floating iPad keyboards (`touchesBottom` and horizontal-span checks) and returning 0 on hide.
KeyboardGeometryResult compute_keyboard_geometry(const KeyboardGeometryInput &in) noexcept;

/// Encodes `(height, animation_duration_ms, flags)` into the canonical 8-byte LE wire payload for
/// `(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS)`.
void encode_keyboard_insets_le(
    float height,
    uint16_t animation_duration_ms,
    uint16_t flags,
    uint8_t out[_Nonnull NV_WINDOW_KEYBOARD_INSETS_BYTES]) noexcept;

/// Encodes `(top, right, bottom, left)` into the canonical 16-byte LE wire payload for
/// `(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS)`.
void encode_safe_area_insets_le(
    float top,
    float right,
    float bottom,
    float left,
    uint8_t out[_Nonnull NV_WINDOW_SAFE_AREA_INSETS_BYTES]) noexcept;

/// Computes and encodes iOS Dynamic Island / Notch geometry into `out`, returning byte length (`20..=116`).
size_t encode_ios_display_cutout_le(
    CGSize view_size,
    float safe_top, float safe_right, float safe_bottom, float safe_left,
    bool is_phone,
    uint8_t out[_Nonnull NV_DISPLAY_CUTOUT_MAX_BYTES]) noexcept;

/// Computes and encodes macOS MacBook Pro camera notch overlap (macOS 12+ `NSScreen.auxiliaryTopLeftArea` /
/// `auxiliaryTopRightArea` / `safeAreaInsets`) in flipped view-local coordinates, returning byte length.
size_t encode_macos_notch_cutout_le(
    CGRect screen_frame, CGRect aux_left, CGRect aux_right, CGFloat safe_top,
    CGRect view_in_screen, uint8_t out[_Nonnull NV_DISPLAY_CUTOUT_MAX_BYTES]) noexcept;

}  // namespace nv::apple

#if !TARGET_OS_OSX

NS_ASSUME_NONNULL_BEGIN

/// Observes UIKit keyboard frame notifications, interactive `keyboardLayoutGuide` drag frames, and
/// `safeAreaInsets` changes, pushing deduplicated canonical `NV_SERVICE_WINDOW` payloads directly
/// into `NvAppleComponentHost` with zero heap allocations on steady-state frames.
@interface NvAppleKeyboardObserver : NSObject

- (instancetype)initWithView:(UIView *)view host:(NvAppleComponentHost *)host NS_DESIGNATED_INITIALIZER;
- (instancetype)init NS_UNAVAILABLE;

/// Pushes updated safe-area insets (deduped against the last sent 16-byte payload).
/// Returns `YES` when a new payload was delivered to the host.
- (BOOL)pushSafeAreaInsets:(UIEdgeInsets)insets;

/// Pushes updated hardware display cutout geometry for `view` (deduped against last sent payload).
/// Returns `YES` when a new payload was delivered to the host.
- (BOOL)pushDisplayCutoutForView:(UIView *)view;
/// Variant using explicit `safeAreaInsets` (e.g. seeding `UIWindow.safeAreaInsets` pre-attach).
- (BOOL)pushDisplayCutoutForView:(UIView *)view safeAreaInsets:(UIEdgeInsets)insets;

/// Syncs interactive drag-to-dismiss height from `view.keyboardLayoutGuide.layoutFrame` (iOS 15+).
- (void)syncInteractiveKeyboardLayoutGuide;

/// Sets `view.keyboardLayoutGuide.keyboardDismissPadding` on iOS 17+ so interactive drag-to-dismiss
/// starts at the top of an accessory bar (no-op on earlier iOS / tvOS).
- (void)setAccessoryDismissPadding:(CGFloat)padding;

/// Starts/stops lightweight `CADisplayLink` per-frame tracking during an interactive scroll drag.
- (void)beginInteractiveTracking;
- (void)endInteractiveTracking;

/// Removes all notification observers and stops any active display link. Safe to call repeatedly.
- (void)invalidate;

@end

NS_ASSUME_NONNULL_END

#endif
