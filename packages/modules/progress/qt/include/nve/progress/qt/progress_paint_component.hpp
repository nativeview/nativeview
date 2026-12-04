// `nve.progress` Qt 6 `PaintComponent` plugin (`nve::progress_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <NveQtComponent.hpp>
#include <nve/progress/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <cstdint>
#include <memory>

namespace nve::progress_qt {

bool paint_progress(QPainter& p, const QRectF& bounds, const progress::ProgressEntry& entry, int64_t now_epoch_s);

[[nodiscard]] std::unique_ptr<nve::qt::QtPaintComponent> make_progress_paint_component();

}  // namespace nve::progress_qt
