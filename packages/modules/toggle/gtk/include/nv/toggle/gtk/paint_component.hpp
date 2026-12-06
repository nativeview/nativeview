// `nv.toggle` GTK4 `PaintComponent` plugin (`nv::toggle_gtk`).
#pragma once

#include <cairo.h>
#include <nv/gtk/component.hpp>
#include <nv/toggle/paint_state.hpp>

#include <memory>

namespace nv::toggle_gtk {

bool render_toggle_to_cairo(cairo_t* cr, double width, double height, const toggle::ToggleEntry& entry) noexcept;

[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_toggle_paint_component();

}  // namespace nv::toggle_gtk
