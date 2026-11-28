#pragma once

#import "NveAppleSupport.h"

#include <cstdint>

@class NveAppleComponentHost;

namespace nve::apple {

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
/// `(NVE_SERVICE_WINDOW, NVE_EVENT_WINDOW_KEYBOARD_INSETS)`.
void encode_keyboard_insets_le(
    float height,
    uint16_t animation_duration_ms,
    uint16_t flags,
    uint8_t out[_Nonnull NVE_WINDOW_KEYBOARD_INSETS_BYTES]) noexcept;

/// Encodes `(top, right, bottom, left)` into the canonical 16-byte LE wire payload for
/// `(NVE_SERVICE_WINDOW, NVE_EVENT_WINDOW_SAFE_AREA_INSETS)`.
void encode_safe_area_insets_le(
    float top,
    float right,
    float bottom,
    float left,
    uint8_t out[_Nonnull NVE_WINDOW_SAFE_AREA_INSETS_BYTES]) noexcept;

}  // namespace nve::apple

#if !TARGET_OS_OSX

NS_ASSUME_NONNULL_BEGIN

/// Observes UIKit keyboard frame notifications, interactive `keyboardLayoutGuide` drag frames, and
/// `safeAreaInsets` changes, pushing deduplicated canonical `NVE_SERVICE_WINDOW` payloads directly
/// into `NveAppleComponentHost` with zero heap allocations on steady-state frames.
@interface NveAppleKeyboardObserver : NSObject

- (instancetype)initWithView:(UIView *)view host:(NveAppleComponentHost *)host NS_DESIGNATED_INITIALIZER;
- (instancetype)init NS_UNAVAILABLE;

/// Pushes updated safe-area insets (deduped against the last sent 16-byte payload).
- (void)pushSafeAreaInsets:(UIEdgeInsets)insets;

/// Syncs interactive drag-to-dismiss height from `view.keyboardLayoutGuide.layoutFrame` (iOS 15+).
- (void)syncInteractiveKeyboardLayoutGuide;

/// Removes all notification observers. Safe to call repeatedly.
- (void)invalidate;

@end

NS_ASSUME_NONNULL_END

#endif
