// `nve.chart` GTK4 `PaintComponent` plugin (`nve::charts_gtk`).
#pragma once

#include <cairo.h>
#include <NveGtkComponent.hpp>
#include <nve/charts/paint_state.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

namespace nve::charts_gtk {

bool render_chart_to_cairo(cairo_t* cr, double width, double height, const charts::ChartSpecModelView& spec,
                           const charts::ChartPalette& palette, charts::ChartLayoutCache* cache = nullptr,
                           uint64_t spec_generation = 0u,
                           std::optional<charts::ChartSelection> selected = std::nullopt) noexcept;

bool render_chart_to_cairo(cairo_t* cr, double width, double height, std::span<const uint8_t> spec_bytes,
                           const charts::ChartPalette& palette,
                           std::optional<charts::ChartSelection> selected = std::nullopt) noexcept;

[[nodiscard]] std::unique_ptr<nve::gtk::GtkPaintComponent> make_charts_paint_component();

}  // namespace nve::charts_gtk
