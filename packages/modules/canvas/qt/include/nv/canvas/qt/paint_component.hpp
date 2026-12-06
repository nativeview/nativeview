// `nv.canvas` Qt 6 `PaintComponent` plugin (`nv::canvas_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <nv/qt/component.hpp>
#include <nv/canvas/canvas.hpp>

#include <QImage>
#include <QPainter>
#include <QRectF>
#include <QSizeF>

#include <cstdint>
#include <memory>
#include <span>

namespace nv::canvas_qt {

/// Paints all 8 flat `nv.res.draw_list` opcodes into `bounds` (validated first; balanced
/// save/restore even on unbalanced clip stacks). `Clear` replaces pixels on image devices and
/// blends elsewhere.
canvas::DrawListDecodeResult paint_draw_list(QPainter& p, const QRectF& bounds,
                                             std::span<const uint8_t> bytes);

/// Rasterizes a draw list into a HiDPI premultiplied image (null when empty, invalid, or zero-sized).
[[nodiscard]] QImage rasterize_draw_list(std::span<const uint8_t> bytes, QSizeF size, qreal dpr);

/// Factory wired by `NvModuleCatalog.generated.cmake` for Qt 6 host shells.
[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_canvas_paint_component();

}  // namespace nv::canvas_qt
