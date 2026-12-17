// A widget node's opacity, `nv.transform` and `Visual::filter` as one `QGraphicsEffect` (a widget
// takes a single effect): the node's widget, subtree included, renders to a pixmap painted at its opacity through
// the reference matrix (`nv::host::Transform2D`), reaching outside the widget's rect when the
// transform does. The outer-shadow sibling gets the same effect re-based to its own origin. It is
// a `QGraphicsOpacityEffect`, so component widgets that set their own opacity on the node widget
// (`nv.blur_surface`) keep updating the one effect instead of replacing it.
#include <nv/qt/widget_internal.hpp>

#include <QGraphicsOpacityEffect>
#include <QImage>
#include <QPainter>
#include <QPixmap>
#include <QTransform>

#include <algorithm>
#include <cmath>
#include <vector>

namespace nv::qt {

namespace {

/// Three box blurs approximating a Gaussian of deviation `sigma` (device px) on premultiplied ARGB.
void box_blur(QImage& img, float sigma) {
  if (!(sigma > 0.0f)) return;
  const int r = std::max(1, static_cast<int>(std::lround(std::sqrt(12.0 * sigma * sigma / 3.0 + 1.0) / 2.0)));
  const int w = img.width(), h = img.height();
  std::vector<uint32_t> line(static_cast<size_t>(std::max(w, h)));
  const auto pass = [&](bool horizontal) {
    const int n = horizontal ? w : h, lines = horizontal ? h : w;
    for (int l = 0; l < lines; ++l) {
      auto at = [&](int i) -> QRgb& {
        return horizontal ? reinterpret_cast<QRgb*>(img.scanLine(l))[i] : reinterpret_cast<QRgb*>(img.scanLine(i))[l];
      };
      for (int i = 0; i < n; ++i) line[static_cast<size_t>(i)] = at(i);
      int64_t acc[4] = {0, 0, 0, 0};
      const auto add = [&](int i, int sign) {
        if (i < 0 || i >= n) return;  // transparent edges
        const QRgb c = line[static_cast<size_t>(i)];
        acc[0] += sign * qAlpha(c); acc[1] += sign * qRed(c); acc[2] += sign * qGreen(c); acc[3] += sign * qBlue(c);
      };
      for (int i = -r; i < r; ++i) add(i, 1);
      const int span = 2 * r + 1;
      for (int i = 0; i < n; ++i) {
        add(i + r, 1);
        at(i) = qRgba(static_cast<int>(acc[1] / span), static_cast<int>(acc[2] / span), static_cast<int>(acc[3] / span),
                      static_cast<int>(acc[0] / span));
        add(i - r, -1);
      }
    }
  };
  for (int k = 0; k < 3; ++k) { pass(true); pass(false); }
}

/// The 4x5 matrix on unpremultiplied sRGB, output clamped to 0..1, on premultiplied ARGB.
void color_matrix(QImage& img, const host::FilterStage& s) {
  const auto& m = s.f;
  for (int y = 0; y < img.height(); ++y) {
    auto* row = reinterpret_cast<QRgb*>(img.scanLine(y));
    for (int x = 0; x < img.width(); ++x) {
      const QRgb p = row[x];
      const float a = qAlpha(p) / 255.0f;
      const float c[4] = {a > 0 ? qRed(p) / 255.0f / a : 0, a > 0 ? qGreen(p) / 255.0f / a : 0, a > 0 ? qBlue(p) / 255.0f / a : 0, a};
      float o[4];
      for (int i = 0; i < 4; ++i) {
        o[i] = std::clamp(m[i * 5] * c[0] + m[i * 5 + 1] * c[1] + m[i * 5 + 2] * c[2] + m[i * 5 + 3] * c[3] + m[i * 5 + 4], 0.0f, 1.0f);
      }
      row[x] = qRgba(qRound(o[0] * o[3] * 255), qRound(o[1] * o[3] * 255), qRound(o[2] * o[3] * 255), qRound(o[3] * 255));
    }
  }
}

/// Applies `stages` in order to `img` (premultiplied ARGB, device pixels at `dpr` per logical px).
void apply_stages(QImage& img, const host::FilterStages& stages, float dpr) {
  for (const host::FilterStage& s : stages) {
    if (s.kind == NV_FILTER_STAGE_BLUR) {
      box_blur(img, s.f[0] * dpr);
    } else if (s.kind == NV_FILTER_STAGE_MATRIX) {
      color_matrix(img, s);
    } else {
      QImage shadow(img.size(), QImage::Format_ARGB32_Premultiplied);
      shadow.fill(Qt::transparent);
      QPainter sp(&shadow);
      sp.drawImage(QPointF(s.f[0] * dpr, s.f[1] * dpr), img);
      sp.setCompositionMode(QPainter::CompositionMode_SourceIn);
      sp.fillRect(shadow.rect(), QColor::fromRgbF(s.r(), s.g(), s.b(), s.a()));
      sp.end();
      box_blur(shadow, s.f[2] * dpr);
      QPainter p(&shadow);
      p.drawImage(0, 0, img);
      p.end();
      img = std::move(shadow);
    }
  }
}

class NvQtLayerEffect final : public QGraphicsOpacityEffect {
 public:
  explicit NvQtLayerEffect(QObject* parent) : QGraphicsOpacityEffect(parent) {}

  void set(qreal opacity, const QTransform& transform, const host::FilterStages& filter) {
    setOpacity(opacity);
    if (transform == transform_ && filter == filter_) return;
    transform_ = transform;
    filter_ = filter;
    updateBoundingRect();
    update();
  }

  /// `rect` is the widget's rect in its parent's (or the device's) coordinates, so the widget's
  /// own origin is its top-left corner.
  [[nodiscard]] QRectF boundingRectFor(const QRectF& rect) const override {
    const QPointF o = rect.topLeft();
    const qreal out = filter_.paint_outset();
    const QRectF grown = rect.adjusted(-out, -out, out, out);
    return (QTransform::fromTranslate(-o.x(), -o.y()) * transform_ * QTransform::fromTranslate(o.x(), o.y())).mapRect(grown);
  }

 protected:
  void draw(QPainter* painter) override {
    if (!filter_.empty()) {
      // The source in device pixels, padded by the filter's spill, filtered on the CPU.
      QPoint offset;
      const QPixmap pm = sourcePixmap(Qt::DeviceCoordinates, &offset, QGraphicsEffect::PadToEffectiveBoundingRect);
      if (pm.isNull()) return;
      QImage img = pm.toImage().convertToFormat(QImage::Format_ARGB32_Premultiplied);
      apply_stages(img, filter_, static_cast<float>(pm.devicePixelRatio()));
      // Device pixels back to logical coordinates, through the node's matrix, out to the device.
      const QTransform world = painter->worldTransform();
      bool invertible = false;
      const QTransform to_logical = world.inverted(&invertible);
      if (!invertible || !transform_.isInvertible()) return;
      painter->save();
      painter->setOpacity(painter->opacity() * opacity());
      painter->setWorldTransform(to_logical * transform_ * world);
      painter->setRenderHint(QPainter::SmoothPixmapTransform);
      painter->drawImage(offset, img);
      painter->restore();
      return;
    }
    if (transform_.isIdentity()) {
      QGraphicsOpacityEffect::draw(painter);
      return;
    }
    // The source in device pixels (as `QGraphicsOpacityEffect` draws it), mapped back to logical
    // coordinates, through the node's matrix, and out to the device again.
    QPoint offset;
    const QPixmap pm = sourcePixmap(Qt::DeviceCoordinates, &offset, QGraphicsEffect::NoPad);
    if (pm.isNull()) return;
    // A zero scale paints nothing; a singular ancestor transform has no logical space to map back to.
    if (!transform_.isInvertible()) return;
    const QTransform world = painter->worldTransform();
    bool invertible = false;
    const QTransform to_logical = world.inverted(&invertible);
    if (!invertible) return;
    painter->save();
    painter->setOpacity(painter->opacity() * opacity());
    painter->setWorldTransform(to_logical * transform_ * world);
    painter->setRenderHint(QPainter::SmoothPixmapTransform);
    painter->drawPixmap(offset, pm);
    painter->restore();
  }

 private:
  QTransform transform_;
  host::FilterStages filter_;
};

QTransform to_qt(const host::Affine2D& m) { return QTransform(m.a, m.b, m.c, m.d, m.tx, m.ty); }

void set_effect(QWidget* w, qreal opacity, const QTransform& transform, const host::FilterStages& filter = {}) {
  if (w == nullptr) return;
  auto* effect = dynamic_cast<NvQtLayerEffect*>(w->graphicsEffect());
  if (opacity >= 0.999 && transform.isIdentity() && filter.empty()) {
    if (effect != nullptr) w->setGraphicsEffect(nullptr);  // never another owner's effect
    return;
  }
  if (effect == nullptr) {
    effect = new NvQtLayerEffect(w);
    w->setGraphicsEffect(effect);
  }
  effect->set(opacity, transform, filter);
}

}  // namespace

void sync_layer_effect(QtNodeView& v) {
  const host::Affine2D m = v.transform.matrix(v.local.width, v.local.height);
  set_effect(v.widget, v.opacity, to_qt(m), v.filter);
  if (v.shadow == nullptr) return;
  // The shadow widget sits at its own position in the parent: `T(d) * M * T(-d)`, `d` its offset
  // from the node box it paints around (nested or in the top layer alike).
  const QPointF d = QPointF(v.shadow->pos()) - v.shadow->box().topLeft();
  set_effect(v.shadow, v.opacity, to_qt(m.about(static_cast<float>(d.x()), static_cast<float>(d.y()))));
}

}  // namespace nv::qt
