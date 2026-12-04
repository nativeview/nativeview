#pragma once

#import "NveAppleTablePlugin.h"

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nve::gauge::apple {

/// Normalizes `value` within `[min_v, max_v]` into `[0.0, 1.0]` (`+0.0` on invalid bounds).
[[nodiscard]] double normalize_gauge(float value, float min_v, float max_v) noexcept;

/// Paints an `nve.gauge` ring or linear capacity bar into `bounds` of `ctx`.
/// Precondition: `ctx` uses a flipped (top-left origin, Y-down) coordinate system (as provided by
/// `UIView`, flipped `NSView`, and `NveApplePaintHostView`).
bool render_gauge_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, float value, float min_v, float max_v,
                               uint32_t style, std::string_view value_text, std::optional<uint32_t> tint,
                               uint32_t inherited_text_rgba = 0xFF000000u, CGFloat corner_radius = 0.0) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nve.gauge` nodes through `NveApplePaintHostView`.
std::shared_ptr<nve::apple::PaintComponent> make_gauge_paint_component();

}  // namespace nve::gauge::apple
#endif
