// `nve.toggle` GTK4 `PaintComponent` plugin (`nve::toggle_gtk`).
#pragma once

#include <cairo.h>
#include <NveGtkComponent.hpp>
#include <nve/toggle/paint_state.hpp>

#include <memory>

namespace nve::toggle_gtk {

bool render_toggle_to_cairo(cairo_t* cr, double width, double height, const toggle::ToggleEntry& entry) noexcept;

[[nodiscard]] std::unique_ptr<nve::gtk::GtkPaintComponent> make_toggle_paint_component();

}  // namespace nve::toggle_gtk
