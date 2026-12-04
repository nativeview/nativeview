#pragma once

#import "NveAppleTablePlugin.h"

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>
#include <span>

#ifdef __cplusplus
namespace nve::svg::apple {

/// Paints a flat `nve.res.svg_picture` into `bounds` of `ctx` (`xMidYMid meet`; `tint` = CSS
/// `color` of `currentColor` paints; `corner_radius` clips to a rounded rect when `> 0`).
/// Malformed or undrawable payloads make zero CG calls.
bool render_svg_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, std::span<const uint8_t> bytes,
                             std::optional<uint32_t> tint, CGFloat corner_radius = 0.0) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nve.svg` nodes through `NveApplePaintHostView`.
std::shared_ptr<nve::apple::PaintComponent> make_svg_paint_component();

}  // namespace nve::svg::apple
#endif
