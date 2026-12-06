// `nv.toggle` Qt 6 `PaintComponent` plugin (`nv::toggle_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <nv/qt/component.hpp>
#include <nv/toggle/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <memory>

namespace nv::toggle_qt {

bool paint_toggle(QPainter& p, const QRectF& bounds, const toggle::ToggleEntry& entry);

[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_toggle_paint_component();

}  // namespace nv::toggle_qt
