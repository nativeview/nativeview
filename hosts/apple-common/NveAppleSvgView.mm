#import "NveAppleSvgView.h"
#import "nve_apple_cg_draw_core.h"

#include <nve/svg/svg.hpp>

namespace nve::apple {

static_assert(NVE_APPLE_CG_SVG_MAX_OPS == svg::picture::kMaxSvgOps, "SVG max ops parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_FILL == svg::kPaintFill, "SVG paint fill flag parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_STROKE == svg::kPaintStroke, "SVG paint stroke flag parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_EVEN_ODD == svg::kPaintEvenOdd, "SVG paint even-odd flag parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_FILL_CURRENT_COLOR == svg::kPaintFillCurrentColor,
              "SVG paint fill currentColor flag parity");
static_assert(NVE_APPLE_CG_SVG_PAINT_STROKE_CURRENT_COLOR == svg::kPaintStrokeCurrentColor,
              "SVG paint stroke currentColor flag parity");

bool render_svg_to_cgcontext(CGContextRef ctx, CGRect bounds, std::span<const uint8_t> bytes,
                             std::optional<uint32_t> tint) noexcept {
  if (!svg::validated_header(bytes)) return false;
  return nve_apple_cg_svg_render_bytes(
      ctx, bounds, bytes.data(), bytes.size(), tint.has_value(), tint.value_or(0u));
}

}  // namespace nve::apple

@implementation NveAppleSvgView {
  std::optional<uint32_t> _tint;
}

- (void)setTintRgba:(uint32_t)rgba hasTint:(BOOL)hasTint {
  const std::optional<uint32_t> tint = hasTint ? std::optional<uint32_t>(rgba) : std::nullopt;
  if (tint == _tint) return;
  _tint = tint;
  if (self.hasDrawList) [self nveScheduleRedraw];
}

- (void)nvePaintBytes:(const uint8_t *)bytes
               length:(size_t)length
              context:(nullable CGContextRef)ctx
               bounds:(CGRect)bounds {
  (void)nve::apple::render_svg_to_cgcontext(ctx, bounds, std::span<const uint8_t>(bytes, length), _tint);
}

@end
