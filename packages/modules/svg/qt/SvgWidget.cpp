#include <nv/svg/qt/svg_widget.hpp>

#include <QPainter>

namespace nv::svg_qt {

SvgWidget::SvgWidget(QWidget* parent) : QWidget(parent) {}

bool SvgWidget::set_picture(std::span<const uint8_t> bytes) {
  const bool ok = player_.set_picture(bytes);
  update();
  return ok;
}

void SvgWidget::set_props(const svg_cxx::SvgPictureProps& props) {
  player_.set_props(props);
  update();
}

void SvgWidget::set_tint(std::optional<uint32_t> tint) {
  player_.set_tint(tint);
  update();
}

void SvgWidget::set_mirror_horizontal(bool mirror) {
  player_.set_mirror_horizontal(mirror);
  update();
}

void SvgWidget::set_opacity(float opacity) {
  player_.set_opacity(opacity);
  update();
}

void SvgWidget::paintEvent(QPaintEvent*) {
  if (!player_.valid() || width() <= 0 || height() <= 0) return;
  const float opacity = player_.props().opacity;
  if (opacity <= 0.0f) return;
  QPainter painter(this);
  painter.setRenderHint(QPainter::Antialiasing, true);
  if (opacity < 1.0f) {
    painter.setOpacity(static_cast<qreal>(opacity));
  }
  (void)paint_svg(painter, QRectF(0.0, 0.0, static_cast<qreal>(width()), static_cast<qreal>(height())),
                  player_.bytes(), player_.effective_tint(), player_.props().mirror_horizontal);
}

}  // namespace nv::svg_qt
