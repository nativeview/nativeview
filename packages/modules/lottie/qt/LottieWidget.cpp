#include <nv/lottie/qt/lottie_widget.hpp>

#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QTransform>

#include <utility>

namespace nv::lottie_qt {

bool paint_lottie_qt(QPainter& painter, const lottie_cxx::LottiePlayer& player,
                     float x, float y, float width, float height) {
  if (width <= 0.0f || height <= 0.0f || !player.valid()) return false;
  const auto cmds = player.commands();
  if (cmds.empty()) return false;

  painter.save();
  painter.setRenderHint(QPainter::Antialiasing, true);
  painter.setClipRect(QRectF(x, y, width, height), Qt::IntersectClip);
  painter.translate(x, y);

  const auto xf = player.fit_transform(width, height);
  painter.setTransform(QTransform(xf.a, xf.b, xf.c, xf.d, xf.tx, xf.ty), true);

  for (const auto& cmd : cmds) {
    const auto pcmds = player.path_cmds_for(cmd);
    if (pcmds.empty()) continue;
    QPainterPath path;
    path.setFillRule(cmd.even_odd ? Qt::OddEvenFill : Qt::WindingFill);
    for (const auto& pc : pcmds) {
      switch (pc.kind) {
        case lottie_cxx::PathCmdKind::MoveTo:
          path.moveTo(pc.x1, pc.y1);
          break;
        case lottie_cxx::PathCmdKind::LineTo:
          path.lineTo(pc.x1, pc.y1);
          break;
        case lottie_cxx::PathCmdKind::CubicTo:
          path.cubicTo(pc.x1, pc.y1, pc.x2, pc.y2, pc.x3, pc.y3);
          break;
        case lottie_cxx::PathCmdKind::Close:
          path.closeSubpath();
          break;
      }
    }
    const QColor col(cmd.r, cmd.g, cmd.b, cmd.a);
    if (!cmd.is_stroke) {
      painter.fillPath(path, col);
    } else {
      QPen pen(col, cmd.stroke_width);
      pen.setCapStyle(cmd.cap == 0u ? Qt::FlatCap
                                    : (cmd.cap == 2u ? Qt::SquareCap : Qt::RoundCap));
      pen.setJoinStyle(cmd.join == 0u ? Qt::MiterJoin
                                      : (cmd.join == 2u ? Qt::BevelJoin : Qt::RoundJoin));
      pen.setMiterLimit(cmd.miter_limit);
      painter.setBrush(Qt::NoBrush);
      painter.setPen(pen);
      painter.drawPath(path);
    }
  }

  painter.restore();
  return true;
}

LottieWidget::LottieWidget(QWidget* parent) : QWidget(parent), timer_(this) {
  timer_.setTimerType(Qt::PreciseTimer);
  timer_.setInterval(16);
  connect(&timer_, &QTimer::timeout, this, [this]() {
    if (!player_.is_active()) {
      timer_.stop();
      return;
    }
    update();
  });
}

bool LottieWidget::set_asset(std::span<const uint8_t> bytes) {
  const bool ok = player_.set_asset(bytes);
  sync_timer();
  return ok;
}

void LottieWidget::set_props(const lottie_cxx::LottieProps& props) {
  player_.set_props(props);
  sync_timer();
}

void LottieWidget::set_on_complete(lottie_cxx::LottiePlayer::CompleteCallback cb) {
  player_.set_on_complete(std::move(cb));
}

void LottieWidget::sync_timer() {
  if (isVisible() && player_.is_active()) {
    if (!timer_.isActive()) timer_.start();
  } else {
    timer_.stop();
  }
  update();
}

void LottieWidget::paintEvent(QPaintEvent*) {
  if (!player_.valid()) return;
  player_.step_now();
  QPainter painter(this);
  (void)paint_lottie_qt(painter, player_, 0.0f, 0.0f, static_cast<float>(width()),
                        static_cast<float>(height()));
  if (!player_.is_active()) timer_.stop();
}

void LottieWidget::showEvent(QShowEvent* event) {
  QWidget::showEvent(event);
  sync_timer();
}

void LottieWidget::hideEvent(QHideEvent* event) {
  timer_.stop();
  QWidget::hideEvent(event);
}

}  // namespace nv::lottie_qt
