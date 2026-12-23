#include <nv/canvas/qt/paint_component.hpp>
#include <nv/canvas/qt/widget.hpp>

#include <QPainter>

namespace nv::canvas_qt {

CanvasWidget::CanvasWidget(QWidget* parent) : QWidget(parent) {}

canvas::DrawListDecodeResult CanvasWidget::set_draw_list(std::span<const uint8_t> bytes) {
  if (bytes.empty()) {
    clear();
    return canvas::DrawListDecodeResult{canvas::DrawListError::Ok, 0u, 0u};
  }
  const auto check = canvas::validate_draw_list(bytes);
  if (!check.ok()) return check;
  bytes_.assign(bytes.begin(), bytes.end());
  update();
  return check;
}

void CanvasWidget::clear() {
  if (bytes_.empty()) return;
  bytes_.clear();
  update();
}

void CanvasWidget::paintEvent(QPaintEvent*) {
  if (bytes_.empty()) return;
  QPainter painter(this);
  (void)paint_draw_list(painter, QRectF(0.0, 0.0, static_cast<qreal>(width()), static_cast<qreal>(height())), bytes_);
}

}  // namespace nv::canvas_qt
