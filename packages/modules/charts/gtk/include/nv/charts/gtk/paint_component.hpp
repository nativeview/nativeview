// `nv.chart` GTK4 `PaintComponent` plugin (`nv::charts_gtk`).
#pragma once

#include <cairo.h>
#include <nv/gtk/component.hpp>
#include <nv/charts/paint_state.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

namespace nv::charts_gtk {

bool render_chart_to_cairo(cairo_t* cr, double width, double height, const charts::ChartSpecModelView& spec,
                           const charts::ChartPalette& palette, charts::ChartLayoutCache* cache = nullptr,
                           uint64_t spec_generation = 0u,
                           std::optional<charts::ChartSelection> selected = std::nullopt) noexcept;

bool render_chart_to_cairo(cairo_t* cr, double width, double height, std::span<const uint8_t> spec_bytes,
                           const charts::ChartPalette& palette,
                           std::optional<charts::ChartSelection> selected = std::nullopt) noexcept;

[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_charts_paint_component();

}  // namespace nv::charts_gtk
