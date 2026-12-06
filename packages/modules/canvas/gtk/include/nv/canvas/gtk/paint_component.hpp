// `nv.canvas` GTK4 `PaintComponent` plugin (`nv::canvas_gtk`).
#pragma once

#include <cairo.h>
#include <nv/gtk/component.hpp>
#include <nv/canvas/canvas.hpp>

#include <cstdint>
#include <memory>
#include <span>

namespace nv::canvas_gtk {

/// Paints all 8 flat `nv.res.draw_list` opcodes onto `cr` (validated first; balanced save/restore
/// even on corrupt payloads or unbalanced clip stacks).
canvas::DrawListDecodeResult render_draw_list_to_cairo(cairo_t* cr, double width, double height,
                                                       std::span<const uint8_t> bytes) noexcept;

/// Factory wired by `NvModuleCatalog.generated.cmake` for GTK4 host shells.
[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_canvas_paint_component();

}  // namespace nv::canvas_gtk
