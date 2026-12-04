#pragma once

#import "NveAppleTablePlugin.h"

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>

#ifdef __cplusplus
namespace nve::progress::apple {

/// Computes the resolved progress fraction in `[0.0, 1.0]` at `now_epoch_s`, or `std::nullopt` when indeterminate.
[[nodiscard]] std::optional<double> compute_progress_fraction(
    float value, float total, bool indeterminate, bool counts_down, int64_t timer_start_s, int64_t timer_end_s,
    int64_t now_epoch_s) noexcept;

/// Paints an `nve.progress` determinate, timer-interval, or indeterminate bar into `bounds` of `ctx`.
bool render_progress_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, float value, float total,
                                  bool indeterminate, bool counts_down, int64_t timer_start_s, int64_t timer_end_s,
                                  int64_t now_epoch_s, std::optional<uint32_t> tint,
                                  uint32_t fallback_rgba = 0xFF000000u, CGFloat corner_radius = 0.0) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nve.progress` nodes through `NveApplePaintHostView`.
std::shared_ptr<nve::apple::PaintComponent> make_progress_paint_component(
    std::optional<int64_t> fixed_now_s = std::nullopt);

}  // namespace nve::progress::apple
#endif
