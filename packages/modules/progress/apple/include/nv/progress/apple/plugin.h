#pragma once

#import <nv/apple/table_plugin.h>

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>

#ifdef __cplusplus
namespace nv::progress::apple {

/// Computes the resolved progress fraction in `[0.0, 1.0]` at `now_epoch_s`, or `std::nullopt` when indeterminate.
[[nodiscard]] std::optional<double> compute_progress_fraction(
    float value, float total, bool indeterminate, bool counts_down, int64_t timer_start_s, int64_t timer_end_s,
    int64_t now_epoch_s) noexcept;

/// Paints an `nv.progress` determinate, timer-interval, or indeterminate bar into `bounds` of `ctx`.
bool render_progress_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, float value, float total,
                                  bool indeterminate, bool counts_down, int64_t timer_start_s, int64_t timer_end_s,
                                  int64_t now_epoch_s, std::optional<uint32_t> tint,
                                  uint32_t fallback_rgba = 0xFF000000u, CGFloat corner_radius = 0.0) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nv.progress` nodes through `NvApplePaintHostView`.
std::shared_ptr<nv::apple::PaintComponent> make_progress_paint_component(
    std::optional<int64_t> fixed_now_s = std::nullopt);

}  // namespace nv::progress::apple
#endif
