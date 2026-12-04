// `nve.svg` Qt 6 `PaintComponent` plugin (`nve::svg_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <NveQtComponent.hpp>
#include <nve/svg/svg.hpp>

#include <QPainter>
#include <QRectF>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

namespace nve::svg_qt {

/// Paints a flat `nve.res.svg_picture` into `bounds` with `QPainterPath`s (`fillPath` with
/// `Qt::OddEvenFill` / `Qt::WindingFill`, round-capped `strokePath`), uniform `xMidYMid meet`,
/// `tint` is the CSS `color` of `currentColor` paints; malformed or undrawable pictures paint
/// nothing (`false`).
bool paint_svg(QPainter& p, const QRectF& bounds, std::span<const uint8_t> bytes,
               std::optional<uint32_t> tint);

/// Factory wired by `NveModuleCatalog.generated.cmake` for Qt 6 host shells.
[[nodiscard]] std::unique_ptr<nve::qt::QtPaintComponent> make_svg_paint_component();

}  // namespace nve::svg_qt
