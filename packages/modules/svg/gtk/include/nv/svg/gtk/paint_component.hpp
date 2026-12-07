// `nv.svg` GTK4 `PaintComponent` plugin (`nv::svg_gtk`).
#pragma once

#include <cairo.h>
#include <nv/gtk/component.hpp>
#include <nv/svg/svg.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

namespace nv::svg_gtk {

/// Paints a flat `nv.res.svg_picture` into `width x height` of `cr` with cairo paths (uniform
/// `xMidYMid meet`; `tint` is the CSS `color` of `currentColor` paints); malformed or undrawable
/// pictures paint nothing (`false`).
bool render_svg_to_cairo(cairo_t* cr, double width, double height, std::span<const uint8_t> bytes,
                         std::optional<uint32_t> tint, bool mirror_horizontal = false) noexcept;

/// Factory wired by `NvModuleCatalog.generated.cmake` for GTK4 host shells.
[[nodiscard]] std::unique_ptr<nv::gtk::GtkPaintComponent> make_svg_paint_component();

}  // namespace nv::svg_gtk
