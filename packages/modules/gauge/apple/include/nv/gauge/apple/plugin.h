#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/gauge/nv_gauge_tables.generated.h>

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::gauge::apple {

/// Normalizes `value` within `[min_v, max_v]` into `[0.0, 1.0]` (`+0.0` on invalid bounds).
[[nodiscard]] double normalize_gauge(float value, float min_v, float max_v) noexcept;

/// Paints an `nv.gauge` ring or linear capacity bar into `bounds` of `ctx`.
/// Precondition: `ctx` uses a flipped (top-left origin, Y-down) coordinate system (as provided by
/// `UIView`, flipped `NSView`, and `NvApplePaintHostView`).
bool render_gauge_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, float value, float min_v, float max_v,
                               uint32_t style, std::string_view value_text, std::optional<uint32_t> tint,
                               uint32_t inherited_text_rgba = 0xFF000000u, CGFloat corner_radius = 0.0) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nv.gauge` nodes through `NvApplePaintHostView`.
std::shared_ptr<nv::apple::PaintComponent> make_gauge_paint_component();

}  // namespace nv::gauge::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::gauge::apple::make_gauge_paint_component, NV_TABLE_GAUGE_KEY, nullptr)
#endif
