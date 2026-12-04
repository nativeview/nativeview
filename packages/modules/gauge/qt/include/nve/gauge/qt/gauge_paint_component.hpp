// `nve.gauge` Qt 6 `PaintComponent` plugin (`nve::gauge_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <NveQtComponent.hpp>
#include <nve/gauge/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <memory>

namespace nve::gauge_qt {

bool paint_gauge(QPainter& p, const QRectF& bounds, const gauge::GaugeEntry& entry);

[[nodiscard]] std::unique_ptr<nve::qt::QtPaintComponent> make_gauge_paint_component();

}  // namespace nve::gauge_qt
