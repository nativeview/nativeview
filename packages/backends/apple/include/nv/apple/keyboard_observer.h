#pragma once

#import <nv/apple/support.h>

#include <nv/generated/nv_abi.generated.h>

#include <cstdint>
#include <cstring>
#include <optional>

@class NvAppleComponentHost;

namespace nv::apple {

/// Hands `length` bytes of a window event record to the runtime.
bool push_window_record(NvAppleComponentHost *_Nullable host, uint32_t event_id, const void *_Nonnull record,
                        size_t length) noexcept;

/// The last record of one `NV_SERVICE_WINDOW` event a view delivered: an identical one is not sent
/// again. Records are the generated ABI structs, whose bytes are the payload; the runtime cleans
/// and interprets them.
template <class Record>
class WindowRecordSlot {
 public:
  /// `YES` when `record` is news and was delivered.
  BOOL push(NvAppleComponentHost *_Nullable host, uint32_t event_id, const Record &record) noexcept {
    if (last_ && std::memcmp(&*last_, &record, sizeof(Record)) == 0) return NO;
    if (!push_window_record(host, event_id, &record, sizeof(Record))) return NO;
    last_ = record;
    return YES;
  }

  /// Drops the last deduplicated record so the next sample always republishes.
  void reset() noexcept { last_.reset(); }

 private:
  std::optional<Record> last_;
};

/// Whether a keyboard with this end frame is attached to the bottom of the screen. Floating, split
/// and undocked iPad keyboards are not: they cover what the user moved them over, not the bottom.
bool keyboard_is_docked(CGRect keyboard_on_screen, CGRect screen_bounds) noexcept;

/// Insets of a view whose bottom a docked keyboard covers (both rects in view coordinates; an empty
/// `keyboard` is a hidden one).
NvKeyboardInsets keyboard_insets(CGRect view_bounds, CGRect keyboard, double animation_duration_s) noexcept;

/// Exact port of `nativeview_abi::keyboard::keyboard_reveal_limit`: layout y a focused field's
/// bottom edge must stay above while a keyboard shows, or `NAN` when hidden/invalid.
float keyboard_reveal_limit(float layout_height, float keyboard_height, bool visible,
                            bool os_adjusts_resize) noexcept;

/// Exact port of `nativeview_abi::reveal::reveal_delta`: minimal 1D scroll delta bringing
/// `[target_start, target_end]` into `[view_start, view_end]`.
float reveal_delta(float target_start, float target_end, float view_start, float view_end) noexcept;

#if TARGET_OS_OSX
/// Physical corner radii of `view` inside its hosting `NSWindow` (masked to window-flush edges).
NvDisplayCornerRadii mac_display_corners(NSView *_Nullable view) noexcept;
#endif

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

/// Reports what the display cutout of `view` follows from. `insets` stand in for the window's
/// while `view` has none yet. Returns `YES` when a new report was delivered to the host.
- (BOOL)pushDisplayCutoutForView:(UIView *)view safeAreaInsets:(UIEdgeInsets)insets;

/// Reports `view`'s physical display corner radii (masked to screen-flush edges).
/// Returns `YES` when a new payload was delivered to the host.
- (BOOL)pushDisplayCornersForView:(UIView *)view safeAreaInsets:(UIEdgeInsets)insets;

/// Syncs interactive drag-to-dismiss height from `view.keyboardLayoutGuide.layoutFrame` (iOS 15+).
- (void)syncInteractiveKeyboardLayoutGuide;

/// Scrolls ancestor `UIScrollView`s so the active first responder stays above an overlaying keyboard.
- (void)revealFocusedFieldIfOccluded;

/// Sets `view.keyboardLayoutGuide.keyboardDismissPadding` on iOS 17+ so interactive drag-to-dismiss
/// starts at the top of an accessory bar (no-op on earlier iOS / tvOS).
- (void)setAccessoryDismissPadding:(CGFloat)padding;

/// Starts/stops lightweight `CADisplayLink` per-frame tracking during an interactive scroll drag.
- (void)beginInteractiveTracking;
- (void)endInteractiveTracking;

/// Resets deduplicated inset/keyboard caches for Fabric view recycling and resamples current
/// keyboard occlusion when attached to a window so a still-open keyboard reapplies resize mode.
- (void)resetForRecycle;

/// Removes all notification observers and stops any active display link. Safe to call repeatedly.
- (void)invalidate;

@end

NS_ASSUME_NONNULL_END

#endif
