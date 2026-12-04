// `nve.chart` Qt 6 `PaintComponent` plugin (`nve::charts_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <NveQtComponent.hpp>
#include <nve/charts/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <cstdint>
#include <memory>
#include <span>

namespace nve::charts_qt {

bool paint_chart(QPainter& p, const QRectF& bounds, const charts::ChartSpecModelView& spec,
                 const charts::ChartPalette& palette, charts::ChartLayoutCache* cache = nullptr,
                 uint64_t spec_generation = 0u);

bool paint_chart(QPainter& p, const QRectF& bounds, std::span<const uint8_t> spec_bytes,
                 const charts::ChartPalette& palette);

[[nodiscard]] std::unique_ptr<nve::qt::QtPaintComponent> make_charts_paint_component();

}  // namespace nve::charts_qt
