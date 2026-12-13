#pragma once

#import <nv/apple/table_plugin.h>

#include <nv/canvas/draw_list.hpp>
#include <nv/canvas/nv_canvas_tables.generated.h>

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <span>

#ifdef __cplusplus
namespace nv::canvas::apple {

/// Validates and paints all 8 flat `nv.res.draw_list` opcodes onto `ctx` within `bounds`
/// (honoring `nv::canvas::kMaxClipDepth` overflow balancing, RAII clip unwind, and rounded-rect
/// clipping when `corner_radius > 0`). Malformed payloads invoke zero CoreGraphics calls and
/// return the exact `DrawListError`.
nv::canvas::DrawListDecodeResult render_draw_list_to_cgcontext(
    CGContextRef _Nullable ctx,
    CGRect bounds,
    std::span<const uint8_t> bytes,
    CGFloat corner_radius = 0.0) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nv.canvas` nodes through `NvApplePaintHostView`.
std::shared_ptr<nv::apple::PaintComponent> make_canvas_paint_component();

}  // namespace nv::canvas::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::canvas::apple::make_canvas_paint_component, NV_TABLE_CANVAS_KEY, nullptr)
#endif
