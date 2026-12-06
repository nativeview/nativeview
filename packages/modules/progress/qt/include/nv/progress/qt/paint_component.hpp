// `nv.progress` Qt 6 `PaintComponent` plugin (`nv::progress_qt`, shared by Qt Widgets and Qt Quick).
#pragma once

#include <nv/qt/component.hpp>
#include <nv/progress/paint_state.hpp>

#include <QPainter>
#include <QRectF>

#include <cstdint>
#include <memory>

namespace nv::progress_qt {

bool paint_progress(QPainter& p, const QRectF& bounds, const progress::ProgressEntry& entry, int64_t now_epoch_s);

[[nodiscard]] std::unique_ptr<nv::qt::QtPaintComponent> make_progress_paint_component();

}  // namespace nv::progress_qt
