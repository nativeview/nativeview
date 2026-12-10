// The widgets a `NvQtWidget` node view is made of: the painted node frame, foreground overlay,
// and the outer-shadow sibling.
#include <nv/qt/widget_internal.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/drag_events.hpp>

#include <QDragEnterEvent>
#include <QDragLeaveEvent>
#include <QDragMoveEvent>
#include <QDropEvent>
#include <QFocusEvent>
#include <QKeyEvent>
#include <QMimeData>
#include <QMouseEvent>
#include <QPainter>
#include <QPointer>
#include <QRegion>
#include <QUrl>

#include <algorithm>
#include <utility>

namespace nv::qt {

namespace {

const NodeSemantics& no_semantics() {
  static const NodeSemantics kNone;
  return kNone;
}

void extract_qt_mime(const QMimeData* mime, std::vector<std::string>& paths, std::string& text) {
  paths.clear();
  text.clear();
  if (mime == nullptr) return;
  if (mime->hasUrls()) {
    for (const QUrl& u : mime->urls()) {
      if (u.isLocalFile()) {
        const std::string local = u.toLocalFile().toStdString();
        if (!local.empty()) paths.push_back(local);
      }
    }
  }
  if (mime->hasText()) text = mime->text().toStdString();
}

Qt::DropAction qt_masked_drop_action(uint8_t drop_effect, Qt::DropActions possible) noexcept {
  Qt::DropAction preferred = Qt::IgnoreAction;
  switch (host::effective_drop_effect(drop_effect)) {
    case NV_DROP_EFFECT_MOVE: preferred = Qt::MoveAction; break;
    case NV_DROP_EFFECT_LINK: preferred = Qt::LinkAction; break;
    case NV_DROP_EFFECT_COPY: preferred = Qt::CopyAction; break;
    default: return Qt::IgnoreAction;
  }
  if ((possible & preferred) != 0) return preferred;
  if ((possible & Qt::CopyAction) != 0) return Qt::CopyAction;
  if ((possible & Qt::MoveAction) != 0) return Qt::MoveAction;
  if ((possible & Qt::LinkAction) != 0) return Qt::LinkAction;
  return Qt::IgnoreAction;
}

uint8_t nv_drop_effect_from_qt(Qt::DropAction action) noexcept {
  switch (action) {
    case Qt::MoveAction: return NV_DROP_EFFECT_MOVE;
    case Qt::LinkAction: return NV_DROP_EFFECT_LINK;
    case Qt::CopyAction: return NV_DROP_EFFECT_COPY;
    default: return NV_DROP_EFFECT_NONE;
  }
}

QPointF qt_surface_point(const QWidget* widget, const QtNodeView* view, const QPointF& local) noexcept {
  if (widget != nullptr && view != nullptr && view->host != nullptr && view->host->owner_ != nullptr &&
      view->host->owner_->isAncestorOf(widget)) {
    return widget->mapTo(view->host->owner_, local);
  }
  return local;
}

}  // namespace

// --- NvQtNodeWidget ---------------------------------------------------------------------------

NvQtNodeWidget::NvQtNodeWidget(QtNodeView* view, QWidget* parent) : QWidget(parent), view_(view) {
  setAttribute(Qt::WA_NoSystemBackground, true);
  setAutoFillBackground(false);
  setFocusPolicy(Qt::NoFocus);
}

void NvQtNodeWidget::set_visual(const BoxVisual& visual, const QRectF& content_box, bool clip_rounded) {
  NodePaint& n = paint_;
  if (visual == n.visual && content_box == n.content_box && clip_rounded == n.clip_rounded) return;
  const bool mask_changed = clip_rounded != n.clip_rounded || visual.radius != n.visual.radius ||
                            visual.corner_curve != n.visual.corner_curve || visual.clip_path != n.visual.clip_path ||
                            visual.border_shape_bytes != n.visual.border_shape_bytes;
  n.visual = visual;
  n.content_box = content_box;
  n.clip_rounded = clip_rounded;
  if (mask_changed) update_mask();
  update();
  if (view_ != nullptr && view_->foreground != nullptr) view_->foreground->update();
}

const NodeSemantics& NvQtNodeWidget::semantics() const noexcept {
  return view_ != nullptr ? view_->sem : no_semantics();
}

void NvQtNodeWidget::activate() {
  if (view_ != nullptr) view_activate(view_, QPointF(width() * 0.5, height() * 0.5));
}

QList<QPair<QAccessibleInterface*, QAccessible::Relation>> NvQtNodeWidget::accessible_relations(
    QAccessible::Relation match) const {
  return view_ != nullptr ? view_->host->accessible_relations_for(*view_, match)
                          : QList<QPair<QAccessibleInterface*, QAccessible::Relation>>{};
}

QAccessibleInterface* NvQtNodeWidget::active_descendant_interface() const {
  return view_ != nullptr ? view_->host->active_descendant_for(*view_) : nullptr;
}

void NvQtNodeWidget::update_mask() {
  const bool has_clip = paint_.visual.clip_path && paint_.visual.clip_path->active();
  const bool has_shape = paint_.clip_rounded && paint_.visual.has_border_shape();
  const bool has_round = !has_shape && paint_.clip_rounded && paint_.visual.radius > 0.0;
  if ((has_clip || has_shape || has_round) && width() > 0 && height() > 0) {
    const QRectF r(rect());
    QPainterPath p = has_shape   ? box_shape_path(r, paint_.visual.border_shape_bytes, 0.0f)
                     : has_round ? rounded_path(r, paint_.visual.radius, paint_.visual.corner_curve)
                                 : clip_shape_path(r, *paint_.visual.clip_path);
    if ((has_shape || has_round) && has_clip) p = p.intersected(clip_shape_path(r, *paint_.visual.clip_path));
    QRegion region;
    for (const QPolygonF& poly : p.toFillPolygons()) region += QRegion(poly.toPolygon(), p.fillRule());
    setMask(region);
  } else {
    clearMask();
  }
}

void NvQtNodeWidget::resizeEvent(QResizeEvent* event) {
  QWidget::resizeEvent(event);
  if (paint_.clip_rounded || (paint_.visual.clip_path && paint_.visual.clip_path->active()) ||
      paint_.visual.has_border_shape()) {
    update_mask();
  }
  if (view_ != nullptr && view_->foreground != nullptr) view_->foreground->setGeometry(rect());
}

void NvQtNodeWidget::paintEvent(QPaintEvent*) {
  QPainter p(this);
  const QtPaintRegistry* components = (view_ != nullptr && view_->host != nullptr)
                                          ? &view_->host->paint_components()
                                          : nullptr;
  paint_node(p, QRectF(rect()), paint_, components);
}

void NvQtNodeWidget::mousePressEvent(QMouseEvent* event) {
  const float px = static_cast<float>(event->position().x());
  const float py = static_cast<float>(event->position().y());
  const float w = static_cast<float>(width());
  const float h = static_cast<float>(height());
  if ((paint_.visual.clip_path && paint_.visual.clip_path->active() &&
       !host::clip_shape_contains_point(*paint_.visual.clip_path, px, py, w, h)) ||
      (paint_.visual.has_border_shape() &&
       !host::box_shape_contains_point(paint_.visual.border_shape_bytes, px, py, w, h))) {
    event->ignore();
    return;
  }
  const bool activatable = view_ != nullptr && !view_->pointer_events_none && view_->sem.activatable && !view_->sem.disabled;
  if (event->button() != Qt::LeftButton || !activatable) {
    event->ignore();  // bubbles to the nearest pressable ancestor widget
    return;
  }
  pressed_ = true;
  if (view_->host != nullptr) view_->host->set_pressed_node(this);
  if (view_->sem.focusable && !view_->keep_focus_on_press) setFocus(Qt::MouseFocusReason);
  event->accept();
}

void NvQtNodeWidget::mouseReleaseEvent(QMouseEvent* event) {
  if (event->button() != Qt::LeftButton || !pressed_) {
    event->ignore();
    return;
  }
  pressed_ = false;
  if (view_ != nullptr && view_->host != nullptr) view_->host->clear_pressed_node(this);
  event->accept();
  if (view_ != nullptr && view_->host != nullptr && view_->host->consume_raw_pointer_release()) return;
  if (view_ != nullptr && rect().contains(event->position().toPoint())) view_activate(view_, event->position());
}

void NvQtNodeWidget::focusInEvent(QFocusEvent* event) {
  QWidget::focusInEvent(event);
  view_focus(view_, true);
}

void NvQtNodeWidget::focusOutEvent(QFocusEvent* event) {
  QWidget::focusOutEvent(event);
  view_focus(view_, false);
}

void NvQtNodeWidget::keyPressEvent(QKeyEvent* event) {
  const QPointer<NvQtNodeWidget> self(this);
  if (view_ != nullptr) view_key(view_, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
  if (self.isNull()) return;
  const bool activation_key =
      event->key() == Qt::Key_Return || event->key() == Qt::Key_Enter || event->key() == Qt::Key_Space;
  if (activation_key && view_ != nullptr && view_->sem.activatable && !view_->sem.disabled) {
    event->accept();
    activate();
    return;
  }
  QWidget::keyPressEvent(event);
}

void NvQtNodeWidget::keyReleaseEvent(QKeyEvent* event) {
  const QPointer<NvQtNodeWidget> self(this);
  if (view_ != nullptr) view_key(view_, NV_INTERACTION_EVENT_KEY_UP, *event, false);
  if (self.isNull()) return;
  QWidget::keyReleaseEvent(event);
}

void NvQtNodeWidget::dragEnterEvent(QDragEnterEvent* event) {
  if (view_ == nullptr || view_->sem.disabled) {
    event->ignore();
    return;
  }
  std::vector<std::string> paths;
  std::string text;
  extract_qt_mime(event->mimeData(), paths, text);
  const bool has_files = !paths.empty();
  const bool has_text = !text.empty();
  if (!host::drag_accepts_external_drop(view_->drag_accept, view_->drag_events, has_files, has_text, has_files)) {
    event->ignore();
    return;
  }
  const Qt::DropAction action = qt_masked_drop_action(view_->drop_effect, event->possibleActions());
  if (action == Qt::IgnoreAction) {
    event->ignore();
    return;
  }
  const uint8_t eff = nv_drop_effect_from_qt(action);
  view_->drag_session_id = view_->host->next_drag_session_id();
  event->setDropAction(action);
  event->accept();
  const QPointF p = qt_surface_point(this, view_, event->position());
  (void)view_->host->dispatch_external_drag(view_->id, NV_DRAG_DROP_EVENT_DRAG_ENTER, static_cast<float>(p.x()),
                                            static_cast<float>(p.y()), view_->drag_session_id, eff, paths, text);
}

void NvQtNodeWidget::dragMoveEvent(QDragMoveEvent* event) {
  if (view_ == nullptr || view_->sem.disabled) {
    event->ignore();
    return;
  }
  const QMimeData* mime = event->mimeData();
  const bool has_files = mime != nullptr && mime->hasUrls();
  const bool has_text = mime != nullptr && mime->hasText();
  if (!host::drag_accepts_external_drop(view_->drag_accept, view_->drag_events, has_files, has_text, has_files)) {
    event->ignore();
    return;
  }
  const Qt::DropAction action = qt_masked_drop_action(view_->drop_effect, event->possibleActions());
  if (action == Qt::IgnoreAction) {
    event->ignore();
    return;
  }
  const uint8_t eff = nv_drop_effect_from_qt(action);
  if (view_->drag_session_id == 0u) view_->drag_session_id = view_->host->next_drag_session_id();
  event->setDropAction(action);
  event->accept();
  const QPointF p = qt_surface_point(this, view_, event->position());
  (void)view_->host->dispatch_external_drag(view_->id, NV_DRAG_DROP_EVENT_DRAG_OVER, static_cast<float>(p.x()),
                                            static_cast<float>(p.y()), view_->drag_session_id, eff, {});
}

void NvQtNodeWidget::dragLeaveEvent(QDragLeaveEvent* event) {
  event->accept();
  if (view_ == nullptr || view_->drag_session_id == 0u) return;
  const uint32_t sid = std::exchange(view_->drag_session_id, 0u);
  (void)view_->host->dispatch_external_drag(view_->id, NV_DRAG_DROP_EVENT_DRAG_LEAVE, -1.0f, -1.0f, sid,
                                            NV_DROP_EFFECT_NONE, {});
}

void NvQtNodeWidget::dropEvent(QDropEvent* event) {
  if (view_ == nullptr || view_->sem.disabled) {
    event->ignore();
    return;
  }
  std::vector<std::string> paths;
  std::string text;
  extract_qt_mime(event->mimeData(), paths, text);
  const bool has_files = !paths.empty();
  const bool has_text = !text.empty();
  if (!host::drag_accepts_external_drop(view_->drag_accept, view_->drag_events, has_files, has_text, has_files)) {
    event->ignore();
    return;
  }
  const Qt::DropAction action = qt_masked_drop_action(view_->drop_effect, event->possibleActions());
  if (action == Qt::IgnoreAction) {
    event->ignore();
    return;
  }
  const uint8_t eff = nv_drop_effect_from_qt(action);
  const uint32_t sid =
      view_->drag_session_id != 0u ? std::exchange(view_->drag_session_id, 0u) : view_->host->next_drag_session_id();
  const QPointF p = qt_surface_point(this, view_, event->position());
  if (view_->host->dispatch_external_drag(view_->id, NV_DRAG_DROP_EVENT_DROP, static_cast<float>(p.x()),
                                          static_cast<float>(p.y()), sid, eff, paths, text)) {
    event->setDropAction(action);
    event->accept();
  } else {
    event->ignore();
  }
}

// --- NvQtForegroundWidget ---------------------------------------------------------------------

NvQtForegroundWidget::NvQtForegroundWidget(QtNodeView* view, QWidget* parent) : QWidget(parent), view_(view) {
  setAttribute(Qt::WA_TransparentForMouseEvents, true);
  setAttribute(Qt::WA_NoSystemBackground, true);
  setAutoFillBackground(false);
  setFocusPolicy(Qt::NoFocus);
}

void NvQtForegroundWidget::paintEvent(QPaintEvent*) {
  if (view_ == nullptr || view_->host == nullptr || view_->frame == nullptr) return;
  QPainter p(this);
  paint_node_foreground(p, QRectF(rect()), view_->frame->paint(), &view_->host->paint_components());
}

// --- NvQtShadowWidget -------------------------------------------------------------------------

NvQtShadowWidget::NvQtShadowWidget(QWidget* parent) : QWidget(parent) {
  setAttribute(Qt::WA_TransparentForMouseEvents, true);
  setAttribute(Qt::WA_NoSystemBackground, true);
  setFocusPolicy(Qt::NoFocus);
}

void NvQtShadowWidget::set_shadow(const BoxVisual& visual, const QRectF& box) {
  const QRectF area = box.marginsAdded(outer_decoration_margins(visual));
  const QRect px(QPoint(static_cast<int>(std::floor(area.left())), static_cast<int>(std::floor(area.top()))),
                 QPoint(static_cast<int>(std::ceil(area.right())) - 1, static_cast<int>(std::ceil(area.bottom())) - 1));
  if (visual == visual_ && box == box_ && geometry() == px) return;
  visual_ = visual;
  box_ = box;
  setGeometry(px);
  update();
}

void NvQtShadowWidget::paintEvent(QPaintEvent*) {
  QPainter p(this);
  const QRectF local = box_.translated(-QPointF(pos()));
  paint_outer_shadows(p, local, visual_.radius, visual_.shadows);
  paint_outer_box_outline(p, QRectF(rect()), local, visual_);
}

}  // namespace nv::qt
