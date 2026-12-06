// `nv.date_text` Qt 6 `PaintComponent` plugin (`nv::date_text_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <nv/qt/component.hpp>
#include <nv/date_text/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <cstdint>
#include <memory>

namespace nv::date_text_qt {

bool paint_date_text(QPainter& p, const QRectF& bounds, const date_text::DateTextEntry& entry, int64_t now_epoch_s);

[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_date_text_paint_component();

}  // namespace nv::date_text_qt
