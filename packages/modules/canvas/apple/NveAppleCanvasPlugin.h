#pragma once

#import "NveAppleTablePlugin.h"

#include <nve/canvas/draw_list.hpp>

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <span>

#ifdef __cplusplus
namespace nve::canvas::apple {

/// Validates and paints all 8 flat `nve.res.draw_list` opcodes onto `ctx` within `bounds`
/// (honoring `nve::canvas::kMaxClipDepth` overflow balancing, RAII clip unwind, and rounded-rect
/// clipping when `corner_radius > 0`). Malformed payloads invoke zero CoreGraphics calls and
/// return the exact `DrawListError`.
nve::canvas::DrawListDecodeResult render_draw_list_to_cgcontext(
    CGContextRef _Nullable ctx,
    CGRect bounds,
    std::span<const uint8_t> bytes,
    CGFloat corner_radius = 0.0) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nve.canvas` nodes through `NveApplePaintHostView`.
std::shared_ptr<nve::apple::PaintComponent> make_canvas_paint_component();

}  // namespace nve::canvas::apple
#endif
