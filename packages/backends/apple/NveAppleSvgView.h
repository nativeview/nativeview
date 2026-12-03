#pragma once

#import "NveAppleCanvasView.h"

#include <cstdint>
#include <optional>
#include <span>

NS_ASSUME_NONNULL_BEGIN

/// `nve.svg` view: holds flat `nve.res.svg_picture` bytes (the inherited byte storage, redraw
/// counting, and backing-scale handling of `NveAppleCanvasView`) and paints them with CoreGraphics
/// paths (`CGMutablePath` + `CGContextFillPath` / `CGContextEOFillPath` / `CGContextStrokePath`).
@interface NveAppleSvgView : NveAppleCanvasView

/// Sets the `nve.svg` tint (packed `r | g << 8 | b << 16 | a << 24`; `hasTint == NO` paints the
/// picture's own colors) and redraws only when it changed.
- (void)setTintRgba:(uint32_t)rgba hasTint:(BOOL)hasTint;

@end

NS_ASSUME_NONNULL_END

#ifdef __cplusplus
namespace nve::apple {

/// Paints a flat `nve.res.svg_picture` into `bounds` of `ctx` (`xMidYMid meet`; `tint` = CSS `color`
/// of `currentColor` paints). Malformed or undrawable payloads make zero CG calls, return `false`.
bool render_svg_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, std::span<const uint8_t> bytes,
                             std::optional<uint32_t> tint) noexcept;

}  // namespace nve::apple
#endif
