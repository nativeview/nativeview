#ifndef NV_APPLE_PRIVATE_SPI_CORE_H
#define NV_APPLE_PRIVATE_SPI_CORE_H

#include <CoreGraphics/CoreGraphics.h>
#include <TargetConditionals.h>
#include <stdbool.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_WATCH
#import <QuartzCore/QuartzCore.h>
#endif
#if TARGET_OS_IOS && !TARGET_OS_WATCH
#import <UIKit/UIKit.h>
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

/// Returns monotonic uptime in nanoseconds using `mach_absolute_time` + `mach_timebase_info`.
/// Pauses across system sleep so frame deltas never jump across wake events.
uint64_t nv_apple_monotonic_uptime_ns(void);

/// Returns `true` when QuartzCore's private `CAFilter` passes runtime class & selector probing,
/// supports the baseline `gaussianBlur`/`colorMatrix` types, and `nv_private_apis_allowed()` holds.
bool nv_apple_ca_filter_spi_available(void);

/// Returns `true` when QuartzCore's private `CAFilter` advertises `filter_type` (e.g.
/// `"variableBlur"`, `"luminanceCurveMap"`, `"colorSaturate"`, `"gaussianBlur"`, `"colorMatrix"`).
bool nv_apple_ca_filter_supports_type(const char *_Nullable filter_type);

/// Returns `true` when QuartzCore's private `CABackdropLayer` passes runtime probing and
/// `nv_private_apis_allowed()` holds.
bool nv_apple_backdrop_layer_spi_available(void);

/// Returns `true` on iOS when UIKit's private `_UIPortalView` passes runtime probing and
/// `nv_private_apis_allowed()` holds.
bool nv_apple_portal_view_spi_available(void);

#ifdef __OBJC__

/// Creates a QuartzCore `CAFilter` of `type` via runtime probing, or `nil` when disabled/absent.
id _Nullable nv_apple_make_ca_filter(NSString *_Nonnull type);

/// Creates a `CAFilter` of type `"variableBlur"` configured with `inputRadius` and `inputMaskImage`
/// (with `inputNormalizeEdges` enabled). Returns `nil` when disabled or unsupported on the OS.
id _Nullable nv_apple_make_ca_filter_variable_blur(CGFloat radius, CGImageRef _Nullable mask_image);

/// Creates a `CAFilter` of type `"luminanceCurveMap"` with a 4-point curve (`values[4]`) and
/// optional `amount` (`[0, 1]`). Returns `nil` when disabled or unsupported on the OS.
id _Nullable nv_apple_make_ca_filter_luminance_curve_map(const float values[_Nonnull 4], CGFloat amount);

/// Creates a `CAFilter` of type `"colorSaturate"` with `inputAmount = amount`. Returns `nil` when
/// disabled or unsupported on the OS.
id _Nullable nv_apple_make_ca_filter_color_saturate(CGFloat amount);

/// Creates a QuartzCore `CABackdropLayer` with implicit actions disabled for geometry/filters,
/// or `nil` when disabled/absent. watchOS has no `CALayer`, so the return type is `id` there.
#if TARGET_OS_WATCH
id _Nullable nv_apple_make_backdrop_layer(NSString *_Nullable name);
#else
CALayer *_Nullable nv_apple_make_backdrop_layer(NSString *_Nullable name);
#endif

#if TARGET_OS_IOS && !TARGET_OS_WATCH
/// Creates a zero-copy live mirror of `source` backed by `_UIPortalView` when SPI probing succeeds
/// and `source.window != nil`. When `NV_ALLOW_PRIVATE_APIS == 0` or the SPI is unavailable, falls
/// back cleanly to a public `UIGraphicsImageRenderer` snapshot `UIImageView`.
UIView *_Nullable nv_apple_make_portal_view(UIView *_Nonnull source,
                                            bool hides_source,
                                            bool matches_alpha,
                                            bool allows_backdrop_groups);

/// Updates `_UIPortalView` properties (`hidesSourceView`, `matchesAlpha`) on a live portal view;
/// returns `true` when `portal` is a live `_UIPortalView`, `false` for public snapshot fallbacks.
bool nv_apple_portal_view_is_live_spi(UIView *_Nullable view);
#endif

#endif

#ifdef __cplusplus
}
#endif

#endif /* NV_APPLE_PRIVATE_SPI_CORE_H */
