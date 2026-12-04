// `nve.gauge` GTK4 `PaintComponent` plugin (`nve::gauge_gtk`).
#pragma once

#include <cairo.h>
#include <NveGtkComponent.hpp>
#include <nve/gauge/paint_state.hpp>

#include <memory>

namespace nve::gauge_gtk {

bool render_gauge_to_cairo(cairo_t* cr, double width, double height, const gauge::GaugeEntry& entry) noexcept;

[[nodiscard]] std::unique_ptr<nve::gtk::GtkPaintComponent> make_gauge_paint_component();

}  // namespace nve::gauge_gtk
