#pragma once

#import "NveAppleTablePlugin.h"

#include <nve/charts/chart_model.hpp>

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>
#include <span>

#ifdef __cplusplus
namespace nve::charts::apple {

/// Validates and paints a flat `nve.res.chart_spec` with `palette` into `bounds` of `ctx`.
/// Malformed or hash-spoofed payloads make zero CoreGraphics calls and return `false`.
bool render_chart_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, std::span<const uint8_t> spec_bytes,
                               const nve::charts::ChartPalette &palette, CGFloat corner_radius = 0.0,
                               std::optional<nve::charts::ChartSelection> selected = std::nullopt) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nve.chart` nodes through `NveApplePaintHostView`.
std::shared_ptr<nve::apple::PaintComponent> make_charts_paint_component();

}  // namespace nve::charts::apple
#endif
