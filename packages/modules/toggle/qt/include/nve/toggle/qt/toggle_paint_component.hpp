// `nve.toggle` Qt 6 `PaintComponent` plugin (`nve::toggle_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <NveQtComponent.hpp>
#include <nve/toggle/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <memory>

namespace nve::toggle_qt {

bool paint_toggle(QPainter& p, const QRectF& bounds, const toggle::ToggleEntry& entry);

[[nodiscard]] std::unique_ptr<nve::qt::QtPaintComponent> make_toggle_paint_component();

}  // namespace nve::toggle_qt
