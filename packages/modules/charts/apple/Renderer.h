#pragma once

#include <nv/charts/axis.hpp>
#include <nv/charts/render_layout.hpp>

#import <CoreGraphics/CoreGraphics.h>
#include <optional>
#include <vector>

namespace nv::charts::apple {

/// Reusable scratch storage so `PaintComponent::paint()` performs zero `std::vector` heap
/// allocations when painting a pre-decoded `ChartSpecModelView`.
struct ChartRenderScratch {
  std::vector<CGPoint> points;
  std::vector<float> cubic_h;
  std::vector<float> cubic_d;
  std::vector<float> cubic_m;
  TreemapLayoutScratch treemap;
  AxisLayout ax2;

  void reserve_for(const ChartSpecModelView &spec) {
    size_t max_pts = 0u;
    for (const auto &s : spec.series) max_pts = std::max(max_pts, s.points.size());
    if (points.capacity() < max_pts) points.reserve(max_pts);
    if (cubic_h.capacity() < max_pts) cubic_h.reserve(max_pts);
    if (cubic_d.capacity() < max_pts) cubic_d.reserve(max_pts);
    if (cubic_m.capacity() < max_pts) cubic_m.reserve(max_pts);
    if (ax2.ticks.capacity() < 12u) ax2.ticks.reserve(12u);
    treemap.reserve_for(spec);
  }
};

/// Paints an already-decoded `ChartSpecModelView` into `bounds` of `ctx` using `scratch`.
bool render_chart_model(CGContextRef _Nullable ctx, CGRect bounds, const ChartSpecModelView &spec,
                        const ChartPalette &palette, ChartRenderScratch &scratch,
                        CGFloat corner_radius = 0.0,
                        std::optional<ChartSelection> selected = std::nullopt,
                        std::optional<ChartSelection> hovered = std::nullopt) noexcept;

}  // namespace nv::charts::apple
