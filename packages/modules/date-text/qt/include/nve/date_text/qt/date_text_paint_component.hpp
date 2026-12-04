// `nve.date_text` Qt 6 `PaintComponent` plugin (`nve::date_text_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <NveQtComponent.hpp>
#include <nve/date_text/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <cstdint>
#include <memory>

namespace nve::date_text_qt {

bool paint_date_text(QPainter& p, const QRectF& bounds, const date_text::DateTextEntry& entry, int64_t now_epoch_s);

[[nodiscard]] std::unique_ptr<nve::qt::QtPaintComponent> make_date_text_paint_component();

}  // namespace nve::date_text_qt
