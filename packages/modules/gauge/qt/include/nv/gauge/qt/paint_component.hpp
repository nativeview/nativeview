// `nv.gauge` Qt 6 `PaintComponent` plugin (`nv::gauge_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <nv/qt/component.hpp>
#include <nv/gauge/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <memory>

namespace nv::gauge_qt {

bool paint_gauge(QPainter& p, const QRectF& bounds, const gauge::GaugeEntry& entry);

[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_gauge_paint_component();

}  // namespace nv::gauge_qt
