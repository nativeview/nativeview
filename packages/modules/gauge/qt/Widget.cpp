#include <nv/gauge/qt/paint_component.hpp>
#include <nv/gauge/qt/widget.hpp>

#include <QPainter>

#include <bit>

namespace nv::gauge_qt {

GaugeWidget::GaugeWidget(QWidget* parent) : QWidget(parent) {}

void GaugeWidget::set_entry(const gauge::GaugeEntry& entry) {
  if (entry_ == entry) return;
  entry_ = entry;
  update();
}

void GaugeWidget::set_value(float value) {
  if (std::bit_cast<uint32_t>(entry_.value) == std::bit_cast<uint32_t>(value)) return;
  entry_.value = value;
  update();
}

void GaugeWidget::paintEvent(QPaintEvent*) {
  QPainter painter(this);
  (void)paint_gauge(painter, QRectF(0.0, 0.0, static_cast<qreal>(width()), static_cast<qreal>(height())), entry_);
}

}  // namespace nv::gauge_qt
