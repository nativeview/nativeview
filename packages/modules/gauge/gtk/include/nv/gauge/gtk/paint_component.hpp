// `nv.gauge` GTK4 `PaintComponent` plugin (`nv::gauge_gtk`).
#pragma once

#include <cairo.h>
#include <nv/gtk/component.hpp>
#include <nv/gauge/paint_state.hpp>

#include <memory>

namespace nv::gauge_gtk {

bool render_gauge_to_cairo(cairo_t* cr, double width, double height, const gauge::GaugeEntry& entry) noexcept;

[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_gauge_paint_component();

}  // namespace nv::gauge_gtk
