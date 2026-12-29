#ifndef NV_APPLE_SHEET_ANIM_CORE_H
#define NV_APPLE_SHEET_ANIM_CORE_H

#include <CoreGraphics/CoreGraphics.h>
#include <TargetConditionals.h>
#include <stdbool.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if TARGET_OS_IOS && !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

/// Synchronous first-frame native sheet layout metrics computed before presentation so sheets
/// open at their exact content height on frame 1 with zero jump or safe-area collision.
typedef struct NvAppleSheetFirstFrameMetrics {
  CGSize content_size;
  CGFloat detent_height;
  bool uses_custom_detent;
} NvAppleSheetFirstFrameMetrics;

/// Computes clamped first-frame sheet content size and detent height synchronously prior to
/// presentation, honoring safe-area clearance (`safe_top`, `safe_bottom`) and `[min_height, max_height]`.
NvAppleSheetFirstFrameMetrics nv_apple_compute_sheet_first_frame_metrics(
    CGSize measured_content,
    CGSize available_container,
    CGFloat safe_top,
    CGFloat safe_bottom,
    CGFloat min_height,
    CGFloat max_height);

/// Returns `true` on iOS when UIKit's private `_UISheetAnimationController` passes runtime
/// class & selector probing and `nv_private_apis_allowed()` (`nv/host/private_api.h`). Returns `false` on
/// macOS, tvOS, watchOS, visionOS, and strict public-API-only builds.
bool nv_apple_docked_sheet_spi_available(void);

#if defined(__OBJC__) && TARGET_OS_IOS && !TARGET_OS_WATCH
/// Constructs a dynamically subclassed `_UISheetAnimationController` configured with
/// `source_frame` (in window coordinates) and `is_reversed`, wiring optional non-interactive
/// cross-fade animations, completion, and `animationEnded:` cleanup hooks. Returns `nil` when
/// the SPI is unavailable or disabled via `NV_ALLOW_PRIVATE_APIS=0`.
id<UIViewControllerAnimatedTransitioning> _Nullable nv_apple_make_docked_sheet_animator(
    CGRect source_frame,
    bool is_reversed,
    void (^_Nullable animations)(void),
    void (^_Nullable completion)(BOOL finished),
    void (^_Nullable on_ended)(BOOL completed));
#endif

#ifdef __cplusplus
}
#endif

#endif
