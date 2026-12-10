// A widget node's opacity and `nv.transform` as one `QGraphicsEffect` (a widget takes a single
// effect): the node's widget, subtree included, renders to a pixmap painted at its opacity through
// the reference matrix (`nv::host::Transform2D`), reaching outside the widget's rect when the
// transform does. The outer-shadow sibling gets the same effect re-based to its own origin. It is
// a `QGraphicsOpacityEffect`, so component widgets that set their own opacity on the node widget
// (`nv.blur_surface`) keep updating the one effect instead of replacing it.
#include <nv/qt/widget_internal.hpp>

#include <QGraphicsOpacityEffect>
#include <QPainter>
#include <QPixmap>
#include <QTransform>

namespace nv::qt {

namespace {

class NvQtLayerEffect final : public QGraphicsOpacityEffect {
 public:
  explicit NvQtLayerEffect(QObject* parent) : QGraphicsOpacityEffect(parent) {}

  void set(qreal opacity, const QTransform& transform) {
    setOpacity(opacity);
    if (transform == transform_) return;
    transform_ = transform;
    updateBoundingRect();
    update();
  }

  /// `rect` is the widget's rect in its parent's (or the device's) coordinates, so the widget's
  /// own origin is its top-left corner.
  [[nodiscard]] QRectF boundingRectFor(const QRectF& rect) const override {
    const QPointF o = rect.topLeft();
    return (QTransform::fromTranslate(-o.x(), -o.y()) * transform_ * QTransform::fromTranslate(o.x(), o.y())).mapRect(rect);
  }

 protected:
  void draw(QPainter* painter) override {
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
};

QTransform to_qt(const host::Affine2D& m) { return QTransform(m.a, m.b, m.c, m.d, m.tx, m.ty); }

void set_effect(QWidget* w, qreal opacity, const QTransform& transform) {
  if (w == nullptr) return;
  auto* effect = dynamic_cast<NvQtLayerEffect*>(w->graphicsEffect());
  if (opacity >= 0.999 && transform.isIdentity()) {
    if (effect != nullptr) w->setGraphicsEffect(nullptr);  // never another owner's effect
    return;
  }
  if (effect == nullptr) {
    effect = new NvQtLayerEffect(w);
    w->setGraphicsEffect(effect);
  }
  effect->set(opacity, transform);
}

}  // namespace

void sync_layer_effect(QtNodeView& v) {
  const host::Affine2D m = v.transform.matrix(v.local.width, v.local.height);
  set_effect(v.widget, v.opacity, to_qt(m));
  if (v.shadow == nullptr) return;
  // The shadow widget sits at its own position in the parent: `T(d) * M * T(-d)`, `d` its offset
  // from the node box it paints around (nested or in the top layer alike).
  const QPointF d = QPointF(v.shadow->pos()) - v.shadow->box().topLeft();
  set_effect(v.shadow, v.opacity, to_qt(m.about(static_cast<float>(d.x()), static_cast<float>(d.y()))));
}

}  // namespace nv::qt
