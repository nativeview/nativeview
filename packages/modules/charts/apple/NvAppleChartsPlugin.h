#pragma once

#import "NvAppleTablePlugin.h"

#include <nv/charts/chart_model.hpp>

#import <CoreGraphics/CoreGraphics.h>
#include <cstdint>
#include <memory>
#include <optional>
#include <span>

#ifdef __cplusplus
namespace nv::charts::apple {

/// Validates and paints a flat `nv.res.chart_spec` with `palette` into `bounds` of `ctx`.
/// Malformed or hash-spoofed payloads make zero CoreGraphics calls and return `false`.
bool render_chart_to_cgcontext(CGContextRef _Nullable ctx, CGRect bounds, std::span<const uint8_t> spec_bytes,
                               const nv::charts::ChartPalette &palette, CGFloat corner_radius = 0.0,
                               std::optional<nv::charts::ChartSelection> selected = std::nullopt) noexcept;

/// Creates the opt-in Apple `PaintComponent` realizing `nv.chart` nodes through `NvApplePaintHostView`.
std::shared_ptr<nv::apple::PaintComponent> make_charts_paint_component();

}  // namespace nv::charts::apple
#endif
