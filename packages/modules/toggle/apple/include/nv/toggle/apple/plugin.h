#pragma once

#import <nv/apple/table_plugin.h>

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>

#ifdef __cplusplus
namespace nv::toggle::apple {

/// Paints a standalone `nv.toggle` capsule track and circular thumb into `bounds` of `ctx`.
bool render_toggle_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, bool checked, bool disabled,
                                std::optional<uint32_t> tint, CGFloat corner_radius = 0.0) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nv.toggle` nodes through `NvApplePaintHostView`.
std::shared_ptr<nv::apple::PaintComponent> make_toggle_paint_component();

}  // namespace nv::toggle::apple
#endif
