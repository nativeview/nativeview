// `nv.progress` GTK4 `PaintComponent` plugin (`nv::progress_gtk`).
#pragma once

#include <cairo.h>
#include <nv/gtk/component.hpp>
#include <nv/progress/paint_state.hpp>

#include <cstdint>
#include <memory>

namespace nv::progress_gtk {

bool render_progress_to_cairo(cairo_t* cr, double width, double height, const progress::ProgressEntry& entry,
                              int64_t now_epoch_s) noexcept;

[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_progress_paint_component();

}  // namespace nv::progress_gtk
