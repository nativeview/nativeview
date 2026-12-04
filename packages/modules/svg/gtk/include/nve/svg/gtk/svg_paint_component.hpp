// `nve.svg` GTK4 `PaintComponent` plugin (`nve::svg_gtk`).
#pragma once

#include <cairo.h>
#include <NveGtkComponent.hpp>
#include <nve/svg/svg.hpp>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

namespace nve::svg_gtk {

/// Paints a flat `nve.res.svg_picture` into `width x height` of `cr` with cairo paths (uniform
/// `xMidYMid meet`; `tint` is the CSS `color` of `currentColor` paints); malformed or undrawable
/// pictures paint nothing (`false`).
bool render_svg_to_cairo(cairo_t* cr, double width, double height, std::span<const uint8_t> bytes,
                         std::optional<uint32_t> tint) noexcept;

/// Factory wired by `NveModuleCatalog.generated.cmake` for GTK4 host shells.
[[nodiscard]] std::unique_ptr<nve::gtk::GtkPaintComponent> make_svg_paint_component();

}  // namespace nve::svg_gtk
