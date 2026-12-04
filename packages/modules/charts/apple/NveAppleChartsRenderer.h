#pragma once

#include <nve/charts/chart_render_layout.hpp>

#import <CoreGraphics/CoreGraphics.h>
#include <optional>
#include <vector>

namespace nve::charts::apple {

/// Reusable scratch storage so `PaintComponent::paint()` performs zero `std::vector` heap
/// allocations when painting a pre-decoded `ChartSpecModelView`.
struct ChartRenderScratch {
  std::vector<CGPoint> points;
  TreemapLayoutScratch treemap;

  void reserve_for(const ChartSpecModelView &spec) {
    size_t max_pts = 0u;
    for (const auto &s : spec.series) max_pts = std::max(max_pts, s.points.size());
    if (points.capacity() < max_pts) points.reserve(max_pts);
    treemap.reserve_for(spec);
  }
};

/// Paints an already-decoded `ChartSpecModelView` into `bounds` of `ctx` using `scratch`.
bool render_chart_model(CGContextRef _Nullable ctx, CGRect bounds, const ChartSpecModelView &spec,
                        const ChartPalette &palette, ChartRenderScratch &scratch,
                        CGFloat corner_radius = 0.0,
                        std::optional<ChartSelection> selected = std::nullopt) noexcept;

}  // namespace nve::charts::apple
