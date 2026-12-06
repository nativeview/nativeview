// `nv.date_text` GTK4 `PaintComponent` plugin (`nv::date_text_gtk`).
#pragma once

#include <cairo.h>
#include <nv/gtk/component.hpp>
#include <nv/date_text/paint_state.hpp>

#include <cstdint>
#include <memory>

namespace nv::date_text_gtk {

bool render_date_text_to_cairo(cairo_t* cr, double width, double height, const date_text::DateTextEntry& entry,
                               int64_t now_epoch_s) noexcept;

[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_date_text_paint_component();

}  // namespace nv::date_text_gtk
