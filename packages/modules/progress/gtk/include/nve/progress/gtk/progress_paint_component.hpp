// `nve.progress` GTK4 `PaintComponent` plugin (`nve::progress_gtk`).
#pragma once

#include <cairo.h>
#include <NveGtkComponent.hpp>
#include <nve/progress/paint_state.hpp>

#include <cstdint>
#include <memory>

namespace nve::progress_gtk {

bool render_progress_to_cairo(cairo_t* cr, double width, double height, const progress::ProgressEntry& entry,
                              int64_t now_epoch_s) noexcept;

[[nodiscard]] std::unique_ptr<nve::gtk::GtkPaintComponent> make_progress_paint_component();

}  // namespace nve::progress_gtk
