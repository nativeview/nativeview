// `nve.date_text` GTK4 `PaintComponent` plugin (`nve::date_text_gtk`).
#pragma once

#include <cairo.h>
#include <NveGtkComponent.hpp>
#include <nve/date_text/paint_state.hpp>

#include <cstdint>
#include <memory>

namespace nve::date_text_gtk {

bool render_date_text_to_cairo(cairo_t* cr, double width, double height, const date_text::DateTextEntry& entry,
                               int64_t now_epoch_s) noexcept;

[[nodiscard]] std::unique_ptr<nve::gtk::GtkPaintComponent> make_date_text_paint_component();

}  // namespace nve::date_text_gtk
