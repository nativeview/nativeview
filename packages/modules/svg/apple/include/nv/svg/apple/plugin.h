#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/svg/nv_svg_tables.generated.h>

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>
#include <span>

#ifdef __cplusplus
namespace nv::svg::apple {

/// Paints a flat `nv.res.svg_picture` into `bounds` of `ctx` (`xMidYMid meet`; `tint` = CSS
/// `color` of `currentColor` paints; `corner_radius` clips to a rounded rect when `> 0`).
/// Malformed or undrawable payloads make zero CG calls.
bool render_svg_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, std::span<const uint8_t> bytes,
                             std::optional<uint32_t> tint, CGFloat corner_radius = 0.0,
                             bool mirror_horizontal = false) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nv.svg` nodes through `NvApplePaintHostView`.
std::shared_ptr<nv::apple::PaintComponent> make_svg_paint_component();

}  // namespace nv::svg::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::svg::apple::make_svg_paint_component, NV_TABLE_SVG_KEY, nullptr)
#endif
