#include <nv/lottie/qt/lottie_widget.hpp>

#include <QBrush>
#include <QImage>
#include <QLinearGradient>
#include <QPaintDevice>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QRadialGradient>
#include <QTransform>

#include <algorithm>
#include <cmath>
#include <memory>
#include <utility>
#include <vector>

namespace nv::lottie_qt {

namespace {

QBrush make_qt_brush(const lottie_cxx::DrawCommand& cmd,
                     std::span<const lottie_cxx::GradientStop> stops) {
  if (cmd.paint_kind != lottie_cxx::DrawPaintKind::GradientFill &&
      cmd.paint_kind != lottie_cxx::DrawPaintKind::GradientStroke) {
    return QBrush(QColor(cmd.r, cmd.g, cmd.b, cmd.a));
  }
  if (stops.empty()) return QBrush(Qt::NoBrush);
  auto apply_stops = [&](QGradient& g) {
    g.setSpread(QGradient::PadSpread);
    for (const auto& s : stops) g.setColorAt(s.offset, QColor(s.r, s.g, s.b, s.a));
  };
  if (cmd.radial) {
    const qreal r = std::max<qreal>(std::hypot(cmd.grad_ex - cmd.grad_sx, cmd.grad_ey - cmd.grad_sy), 1e-4);
    QRadialGradient g(cmd.grad_sx, cmd.grad_sy, r, cmd.grad_fx, cmd.grad_fy);
    apply_stops(g);
    return QBrush(g);
  }
  qreal ex = cmd.grad_ex, ey = cmd.grad_ey;
  if (std::hypot(ex - cmd.grad_sx, ey - cmd.grad_sy) <= 1e-4) ex = cmd.grad_sx + 1.0;
  QLinearGradient g(cmd.grad_sx, cmd.grad_sy, ex, ey);
  apply_stops(g);
  return QBrush(g);
}

}  // namespace

bool paint_lottie_qt(QPainter& painter, const lottie_cxx::LottiePlayer& player,
                     float x, float y, float width, float height) {
  if (width <= 0.0f || height <= 0.0f || !player.valid()) return false;
  const auto cmds = player.commands();
  if (cmds.empty()) return false;

  painter.save();
  painter.setRenderHint(QPainter::Antialiasing, true);
  painter.setClipRect(QRectF(x, y, width, height), Qt::IntersectClip);
  painter.translate(x, y);
  const QTransform outer_base = painter.transform();
  const auto xf = player.fit_transform(width, height);
  const QTransform fit_xf(xf.a, xf.b, xf.c, xf.d, xf.tx, xf.ty);
  painter.setTransform(fit_xf, true);

  const qreal dpr = std::max<qreal>(painter.device() ? painter.device()->devicePixelRatioF() : 1.0, 1.0);
  const int iw = std::max(1, static_cast<int>(std::ceil(width * dpr)));
  const int ih = std::max(1, static_cast<int>(std::ceil(height * dpr)));

  struct MatteLayer {
    QImage img;
    std::unique_ptr<QPainter> p;
    bool inverted = false;
  };
  std::vector<MatteLayer> stack;
  QPainter* cur = &painter;

  for (const auto& cmd : cmds) {
    using K = lottie_cxx::DrawPaintKind;
    if (cmd.paint_kind == K::BeginMatteLayer || cmd.paint_kind == K::BeginMatteMask) {
      MatteLayer layer{QImage(iw, ih, QImage::Format_ARGB32_Premultiplied), nullptr, cmd.matte_inverted};
      layer.img.setDevicePixelRatio(dpr);
      layer.img.fill(Qt::transparent);
      stack.push_back(std::move(layer));
      auto& back = stack.back();
      back.p = std::make_unique<QPainter>(&back.img);
      back.p->setRenderHint(QPainter::Antialiasing, true);
      back.p->setTransform(fit_xf);
      cur = back.p.get();
      continue;
    }
    if (cmd.paint_kind == K::EndMatteLayer) {
      if (stack.size() >= 2u) {
        MatteLayer mask = std::move(stack.back()); stack.pop_back();
        mask.p->end();
        MatteLayer content = std::move(stack.back()); stack.pop_back();
        content.p->save();
        content.p->resetTransform();
        content.p->setCompositionMode(mask.inverted ? QPainter::CompositionMode_DestinationOut
                                                    : QPainter::CompositionMode_DestinationIn);
        content.p->drawImage(0, 0, mask.img);
        content.p->restore();
        content.p->end();
        cur = stack.empty() ? &painter : stack.back().p.get();
        cur->save();
        if (stack.empty()) cur->setTransform(outer_base); else cur->resetTransform();
        cur->drawImage(0, 0, content.img);
        cur->restore();
      }
      continue;
    }

    const auto pcmds = player.path_cmds_for(cmd);
    if (pcmds.empty()) continue;
    QPainterPath path;
    path.setFillRule(cmd.even_odd ? Qt::OddEvenFill : Qt::WindingFill);
    for (const auto& pc : pcmds) {
      if (pc.kind == lottie_cxx::PathCmdKind::MoveTo) path.moveTo(pc.x1, pc.y1);
      else if (pc.kind == lottie_cxx::PathCmdKind::LineTo) path.lineTo(pc.x1, pc.y1);
      else if (pc.kind == lottie_cxx::PathCmdKind::CubicTo) path.cubicTo(pc.x1, pc.y1, pc.x2, pc.y2, pc.x3, pc.y3);
      else path.closeSubpath();
    }
    const QBrush brush = make_qt_brush(cmd, player.gradient_stops_for(cmd));
    if (brush.style() == Qt::NoBrush) continue;
    if (!cmd.is_stroke()) {
      cur->fillPath(path, brush);
    } else {
      QPen pen(brush, cmd.stroke_width);
      pen.setCapStyle(cmd.cap == 0u ? Qt::FlatCap : (cmd.cap == 2u ? Qt::SquareCap : Qt::RoundCap));
      pen.setJoinStyle(cmd.join == 0u ? Qt::MiterJoin : (cmd.join == 2u ? Qt::BevelJoin : Qt::RoundJoin));
      pen.setMiterLimit(cmd.miter_limit);
      const auto dashes = player.dashes_for(cmd);
      if (!dashes.empty()) {
        QList<qreal> pat;
        pat.reserve(static_cast<qsizetype>(dashes.size()));
        const qreal inv_w = 1.0 / std::max<qreal>(cmd.stroke_width, 1e-4);
        for (float d : dashes) pat.append(d * inv_w);
        pen.setDashPattern(pat);
        pen.setDashOffset(cmd.dash_offset * inv_w);
      }
      cur->setBrush(Qt::NoBrush);
      cur->setPen(pen);
      cur->drawPath(path);
    }
  }
  while (!stack.empty()) { stack.back().p->end(); stack.pop_back(); }
  painter.restore();
  return true;
}

LottieWidget::LottieWidget(QWidget* parent) : QWidget(parent), timer_(this) {
  timer_.setTimerType(Qt::PreciseTimer);
  timer_.setInterval(16);
  connect(&timer_, &QTimer::timeout, this, [this]() {
    if (!player_.is_active()) { timer_.stop(); return; }
    update();
  });
}

bool LottieWidget::set_asset(std::span<const uint8_t> bytes) { const bool ok = player_.set_asset(bytes); sync_timer(); return ok; }
void LottieWidget::set_props(const lottie_cxx::LottieProps& props) { player_.set_props(props); sync_timer(); }
void LottieWidget::set_on_complete(lottie_cxx::LottiePlayer::CompleteCallback cb) { player_.set_on_complete(std::move(cb)); }

void LottieWidget::sync_timer() {
  if (isVisible() && player_.is_active()) { if (!timer_.isActive()) timer_.start(); }
  else { timer_.stop(); }
  update();
}

void LottieWidget::paintEvent(QPaintEvent*) {
  if (!player_.valid()) return;
  player_.step_now();
  QPainter painter(this);
  (void)paint_lottie_qt(painter, player_, 0.0f, 0.0f, static_cast<float>(width()), static_cast<float>(height()));
  if (!player_.is_active()) timer_.stop();
}

void LottieWidget::showEvent(QShowEvent* event) { QWidget::showEvent(event); sync_timer(); }
void LottieWidget::hideEvent(QHideEvent* event) { timer_.stop(); QWidget::hideEvent(event); }

}  // namespace nv::lottie_qt
