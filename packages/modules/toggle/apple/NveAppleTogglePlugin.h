#pragma once

#import "NveAppleTablePlugin.h"

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>

#ifdef __cplusplus
namespace nve::toggle::apple {

/// Paints a standalone `nve.toggle` capsule track and circular thumb into `bounds` of `ctx`.
bool render_toggle_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, bool checked, bool disabled,
                                std::optional<uint32_t> tint, CGFloat corner_radius = 0.0) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nve.toggle` nodes through `NveApplePaintHostView`.
std::shared_ptr<nve::apple::PaintComponent> make_toggle_paint_component();

}  // namespace nve::toggle::apple
#endif
