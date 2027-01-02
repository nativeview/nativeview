// The widgets a `NvQtWidget` node view is made of: the painted node frame, foreground overlay,
// and the outer-shadow sibling.
#include <nv/qt/widget_internal.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/drag_events.hpp>

#include <QBuffer>
#include <QClipboard>
#include <QDragEnterEvent>
#include <QDragLeaveEvent>
#include <QDragMoveEvent>
#include <QDropEvent>
#include <QFocusEvent>
#include <QGuiApplication>
#include <QImage>
#include <QKeyEvent>
#include <QMimeData>
#include <QMouseEvent>
#include <QPainter>
#include <QPointer>
#include <QRegion>
#include <QUrl>

#include <algorithm>
#include <array>
#include <utility>

namespace nv::qt {

namespace {

const NodeSemantics& no_semantics() { static const NodeSemantics kNone; return kNone; }

void extract_qt_mime(const QMimeData* mime, std::vector<std::string>& paths, std::string& text) {
  paths.clear(); text.clear();
  if (mime == nullptr) return;
  if (mime->hasUrls()) {
    for (const QUrl& u : mime->urls()) {
      if (u.isLocalFile()) { if (std::string local = u.toLocalFile().toStdString(); !local.empty()) paths.push_back(std::move(local)); }
    }
  }
  if (mime->hasText()) text = mime->text().toStdString();
}

Qt::DropAction qt_masked_drop_action(uint8_t drop_effect, Qt::DropActions possible) noexcept {
  const uint8_t eff = host::effective_drop_effect(drop_effect);
  Qt::DropAction pref = eff == NV_DROP_EFFECT_MOVE ? Qt::MoveAction : eff == NV_DROP_EFFECT_LINK ? Qt::LinkAction
                      : eff == NV_DROP_EFFECT_COPY ? Qt::CopyAction : Qt::IgnoreAction;
  if (pref == Qt::IgnoreAction) return Qt::IgnoreAction;
  if ((possible & pref) != 0) return pref;
  for (Qt::DropAction fb : {Qt::CopyAction, Qt::MoveAction, Qt::LinkAction}) if ((possible & fb) != 0) return fb;
  return Qt::IgnoreAction;
}

uint8_t nv_drop_effect_from_qt(Qt::DropAction a) noexcept {
  return a == Qt::MoveAction ? NV_DROP_EFFECT_MOVE : a == Qt::LinkAction ? NV_DROP_EFFECT_LINK
       : a == Qt::CopyAction ? NV_DROP_EFFECT_COPY : NV_DROP_EFFECT_NONE;
}

QPointF qt_surface_point(const QWidget* w, const QtNodeView* v, const QPointF& local) noexcept {
  if (w != nullptr && v != nullptr && v->host != nullptr && v->host->owner_ != nullptr && v->host->owner_->isAncestorOf(w)) {
    return w->mapTo(v->host->owner_, local);
  }
  return local;
}

Qt::DropAction validate_drag(const QtNodeView* view, bool has_files, bool has_text, Qt::DropActions possible) noexcept {
  if (view == nullptr || !view->visible || view->sem.disabled) return Qt::IgnoreAction;
  if (!host::drag_accepts_external_drop(view->drag_accept, view->drag_events, has_files, has_text, has_files)) return Qt::IgnoreAction;
  return qt_masked_drop_action(view->drop_effect, possible);
}

}  // namespace

NvQtNodeWidget::NvQtNodeWidget(QtNodeView* view, QWidget* parent) : QWidget(parent), view_(view) {
  setAttribute(Qt::WA_NoSystemBackground, true); setAutoFillBackground(false); setFocusPolicy(Qt::NoFocus);
}

void NvQtNodeWidget::set_visual(const BoxVisual& visual, const QRectF& content_box, bool clip_rounded) {
  NodePaint& n = paint_;
  if (visual == n.visual && content_box == n.content_box && clip_rounded == n.clip_rounded) return;
  const bool mask_changed = clip_rounded != n.clip_rounded || visual.radius != n.visual.radius ||
                            visual.corner_curve != n.visual.corner_curve || visual.clip_path_bytes != n.visual.clip_path_bytes ||
                            visual.border_shape_bytes != n.visual.border_shape_bytes || visual.mask_image_bytes != n.visual.mask_image_bytes;
  assign_box_visual(n.visual, visual);
  n.content_box = content_box; n.clip_rounded = clip_rounded;
  if (mask_changed) update_mask();
  update();
  if (view_ != nullptr && view_->foreground != nullptr) view_->foreground->update();
}

const NodeSemantics& NvQtNodeWidget::semantics() const noexcept { return view_ != nullptr ? view_->sem : no_semantics(); }
void NvQtNodeWidget::activate() { if (view_ != nullptr) view_activate(view_, QPointF(width() * 0.5, height() * 0.5)); }

QList<QPair<QAccessibleInterface*, QAccessible::Relation>> NvQtNodeWidget::accessible_relations(QAccessible::Relation match) const {
  return view_ != nullptr ? view_->host->accessible_relations_for(*view_, match) : QList<QPair<QAccessibleInterface*, QAccessible::Relation>>{};
}

QAccessibleInterface* NvQtNodeWidget::active_descendant_interface() const {
  return view_ != nullptr ? view_->host->active_descendant_for(*view_) : nullptr;
}

void NvQtNodeWidget::update_mask() {
  const bool has_clip = paint_.visual.has_clip_path();
  const bool has_shape = paint_.clip_rounded && paint_.visual.has_border_shape();
  const bool has_round = !has_shape && paint_.clip_rounded && paint_.visual.radius > 0.0;
  const auto cutout = host::decode_cutout_mask(paint_.visual.mask_image_bytes);
  if ((has_clip || has_shape || has_round || cutout.has_value()) && width() > 0 && height() > 0) {
    const QRectF r(rect());
    QRegion region;
    if (has_shape || has_round || has_clip) {
      QPainterPath p = has_shape ? box_shape_path(r, paint_.visual.border_shape_bytes, 0.0f)
                       : has_round ? rounded_path(r, paint_.visual.radius, paint_.visual.corner_curve)
                                   : box_shape_path(r, paint_.visual.clip_path_bytes);
      if ((has_shape || has_round) && has_clip) p = p.intersected(box_shape_path(r, paint_.visual.clip_path_bytes));
      for (const QPolygonF& poly : p.toFillPolygons()) region += QRegion(poly.toPolygon(), p.fillRule());
    } else {
      region = QRegion(rect());
    }
    if (cutout.has_value()) {
      for (uint32_t i = 0u; i < cutout->cutout_count; ++i) {
        const QPainterPath hole = box_shape_path(r, cutout->cutout_shape_bytes(i), 0.0f);
        if (!hole.isEmpty()) {
          for (const QPolygonF& poly : hole.toFillPolygons()) region -= QRegion(poly.toPolygon(), Qt::WindingFill);
        }
      }
    }
    setMask(region);
  } else {
    clearMask();
  }
}

void NvQtNodeWidget::resizeEvent(QResizeEvent* event) {
  QWidget::resizeEvent(event);
  if (paint_.clip_rounded || paint_.visual.has_clip_path() || paint_.visual.has_border_shape() || is_cutout_mask(paint_.visual.mask_image_bytes)) {
    update_mask();
  }
  if (view_ != nullptr && view_->foreground != nullptr) view_->foreground->setGeometry(rect());
}

void NvQtNodeWidget::paintEvent(QPaintEvent*) {
  if (view_ != nullptr && !view_->visible) return;
  QPainter p(this);
  if (view_ != nullptr && !paint_.visual.backdrop_filter.empty()) {
    paint_widget_backdrop_filter(p, *view_, *this, paint_.visual);
  }
  paint_node(p, QRectF(rect()), paint_, (view_ != nullptr && view_->host != nullptr) ? &view_->host->paint_components() : nullptr);
}

void NvQtNodeWidget::mousePressEvent(QMouseEvent* event) {
  const float px = static_cast<float>(event->position().x()), py = static_cast<float>(event->position().y());
  const float w = static_cast<float>(width()), h = static_cast<float>(height());
  if ((paint_.visual.has_clip_path() && !host::box_shape_contains_point(paint_.visual.clip_path_bytes, px, py, w, h)) ||
      (paint_.visual.has_border_shape() && !host::box_shape_contains_point(paint_.visual.border_shape_bytes, px, py, w, h)) ||
      !cutout_mask_contains_point(paint_.visual.mask_image_bytes, px, py, w, h)) {
    event->ignore(); return;
  }
  const bool activatable = view_ != nullptr && view_->visible && !view_->pointer_events_none && view_->sem.activatable && !view_->sem.disabled;
  if (event->button() != Qt::LeftButton || !activatable) { event->ignore(); return; }
  pressed_ = true;
  if (view_->host != nullptr) view_->host->set_pressed_node(this);
  if (view_->sem.focusable && !view_->keep_focus_on_press) setFocus(Qt::MouseFocusReason);
  event->accept();
}

void NvQtNodeWidget::mouseReleaseEvent(QMouseEvent* event) {
  if (event->button() != Qt::LeftButton || !pressed_) { event->ignore(); return; }
  pressed_ = false;
  if (view_ != nullptr && view_->host != nullptr) view_->host->clear_pressed_node(this);
  event->accept();
  if (view_ != nullptr && view_->host != nullptr && view_->host->consume_raw_pointer_release()) return;
  if (view_ != nullptr && rect().contains(event->position().toPoint())) view_activate(view_, event->position());
}

void NvQtNodeWidget::focusInEvent(QFocusEvent* event) { QWidget::focusInEvent(event); view_focus(view_, true); }
void NvQtNodeWidget::focusOutEvent(QFocusEvent* event) { QWidget::focusOutEvent(event); view_focus(view_, false); }

void NvQtNodeWidget::keyPressEvent(QKeyEvent* event) {
  const QPointer<NvQtNodeWidget> self(this);
  if (view_ != nullptr) view_key(view_, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
  if (self.isNull()) return;
  if (view_ != nullptr && event->matches(QKeySequence::Paste)) {
    const MappedQtKey mapped = map_qt_key(*event);
    if (view_paste(view_, mapped.flags) || self.isNull()) { event->accept(); return; }
  }
  if ((event->key() == Qt::Key_Return || event->key() == Qt::Key_Enter || event->key() == Qt::Key_Space) &&
      view_ != nullptr && view_->visible && view_->sem.activatable && !view_->sem.disabled) {
    event->accept(); activate(); return;
  }
  QWidget::keyPressEvent(event);
}

bool dispatch_qt_widget_clipboard_paste(QtHost& host, uint32_t target, uint32_t flags) {
  if (target == 0u) return false;
  QClipboard* cb = QGuiApplication::clipboard();
  const QMimeData* mime = cb != nullptr ? cb->mimeData() : nullptr;
  std::optional<QByteArray> text_utf8, html_utf8;
  QByteArray png_bytes;
  if (mime != nullptr) {
    if (mime->hasText()) text_utf8 = mime->text().toUtf8();
    if (mime->hasHtml()) html_utf8 = mime->html().toUtf8();
    if (mime->hasImage()) {
      const QImage img = qvariant_cast<QImage>(mime->imageData());
      if (!img.isNull()) { QBuffer buf(&png_bytes); buf.open(QIODevice::WriteOnly); (void)img.save(&buf, "PNG"); }
    }
  }
  std::optional<std::string_view> opt_text, opt_html;
  if (text_utf8) opt_text = std::string_view(text_utf8->constData(), static_cast<size_t>(text_utf8->size()));
  if (html_utf8) opt_html = std::string_view(html_utf8->constData(), static_cast<size_t>(html_utf8->size()));
  std::array<host::PasteFileSpan, 1> files{};
  size_t file_count = 0u;
  if (!png_bytes.isEmpty()) {
    files[0] = host::PasteFileSpan{"clipboard.png", "image/png",
                                   {reinterpret_cast<const uint8_t*>(png_bytes.constData()),
                                    static_cast<size_t>(png_bytes.size())}};
    file_count = 1u;
  }
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  (void)host.dispatch_paste_ex(target, opt_text, opt_html, {files.data(), file_count}, false, flags, &disp);
  return host::key_default_prevented(disp);
}

bool view_paste(QtNodeView* view, uint32_t flags) {
  if (view == nullptr || view->host == nullptr || view->host->is_subtree_disabled(view)) return false;
  const uint32_t bit = host::event_set_bit(NV_INTERACTION_EVENT_PASTE);
  uint32_t target = view->id;
  int depth = 0;
  for (const QtNodeView* c = view; c != nullptr && depth < 512; c = view->host->logical_parent_of(c), ++depth) {
    if (!c->sem.disabled && (c->interaction_events & bit) != 0u) {
      target = c->id;
      break;
    }
  }
  return dispatch_qt_widget_clipboard_paste(*view->host, target, flags);
}

void NvQtNodeWidget::keyReleaseEvent(QKeyEvent* event) {
  const QPointer<NvQtNodeWidget> self(this);
  if (view_ != nullptr) view_key(view_, NV_INTERACTION_EVENT_KEY_UP, *event, false);
  if (!self.isNull()) QWidget::keyReleaseEvent(event);
}

void NvQtNodeWidget::dragEnterEvent(QDragEnterEvent* event) {
  std::vector<std::string> paths; std::string text;
  extract_qt_mime(event->mimeData(), paths, text);
  const Qt::DropAction action = validate_drag(view_, !paths.empty(), !text.empty(), event->possibleActions());
  if (action == Qt::IgnoreAction) { event->ignore(); return; }
  view_->drag_session_id = view_->host->next_drag_session_id();
  event->setDropAction(action); event->accept();
  const QPointF p = qt_surface_point(this, view_, event->position());
  (void)view_->host->dispatch_external_drag(view_->id, NV_DRAG_DROP_EVENT_DRAG_ENTER, static_cast<float>(p.x()), static_cast<float>(p.y()),
                                            view_->drag_session_id, nv_drop_effect_from_qt(action), paths, text);
}

void NvQtNodeWidget::dragMoveEvent(QDragMoveEvent* event) {
  const QMimeData* mime = event->mimeData();
  const Qt::DropAction action = validate_drag(view_, mime != nullptr && mime->hasUrls(), mime != nullptr && mime->hasText(), event->possibleActions());
  if (action == Qt::IgnoreAction) { event->ignore(); return; }
  if (view_->drag_session_id == 0u) view_->drag_session_id = view_->host->next_drag_session_id();
  event->setDropAction(action); event->accept();
  const QPointF p = qt_surface_point(this, view_, event->position());
  (void)view_->host->dispatch_external_drag(view_->id, NV_DRAG_DROP_EVENT_DRAG_OVER, static_cast<float>(p.x()), static_cast<float>(p.y()),
                                            view_->drag_session_id, nv_drop_effect_from_qt(action), {});
}

void NvQtNodeWidget::dragLeaveEvent(QDragLeaveEvent* event) {
  event->accept();
  if (view_ == nullptr || view_->drag_session_id == 0u) return;
  const uint32_t sid = std::exchange(view_->drag_session_id, 0u);
  (void)view_->host->dispatch_external_drag(view_->id, NV_DRAG_DROP_EVENT_DRAG_LEAVE, -1.0f, -1.0f, sid, NV_DROP_EFFECT_NONE, {});
}

void NvQtNodeWidget::dropEvent(QDropEvent* event) {
  std::vector<std::string> paths; std::string text;
  extract_qt_mime(event->mimeData(), paths, text);
  const Qt::DropAction action = validate_drag(view_, !paths.empty(), !text.empty(), event->possibleActions());
  if (action == Qt::IgnoreAction) { event->ignore(); return; }
  const uint32_t sid = view_->drag_session_id != 0u ? std::exchange(view_->drag_session_id, 0u) : view_->host->next_drag_session_id();
  const QPointF p = qt_surface_point(this, view_, event->position());
  if (view_->host->dispatch_external_drag(view_->id, NV_DRAG_DROP_EVENT_DROP, static_cast<float>(p.x()), static_cast<float>(p.y()),
                                          sid, nv_drop_effect_from_qt(action), paths, text)) {
    event->setDropAction(action); event->accept();
  } else event->ignore();
}

NvQtForegroundWidget::NvQtForegroundWidget(QtNodeView* view, QWidget* parent) : QWidget(parent), view_(view) {
  setAttribute(Qt::WA_TransparentForMouseEvents, true); setAttribute(Qt::WA_NoSystemBackground, true);
  setAutoFillBackground(false); setFocusPolicy(Qt::NoFocus);
}

void NvQtForegroundWidget::paintEvent(QPaintEvent*) {
  if (view_ == nullptr || !view_->visible || view_->host == nullptr || view_->frame == nullptr) return;
  QPainter p(this);
  paint_node_foreground(p, QRectF(rect()), view_->frame->paint(), &view_->host->paint_components());
}

NvQtShadowWidget::NvQtShadowWidget(QWidget* parent) : QWidget(parent) {
  setAttribute(Qt::WA_TransparentForMouseEvents, true); setAttribute(Qt::WA_NoSystemBackground, true); setFocusPolicy(Qt::NoFocus);
}

void NvQtShadowWidget::set_shadow(const BoxVisual& visual, const QRectF& box, const NvQtNodeWidget* owner, qreal text_outset) {
  const QRectF area = box.marginsAdded(outer_decoration_margins(visual, text_outset));
  const QRect px(QPoint(static_cast<int>(std::floor(area.left())), static_cast<int>(std::floor(area.top()))),
                 QPoint(static_cast<int>(std::ceil(area.right())) - 1, static_cast<int>(std::ceil(area.bottom())) - 1));
  if (visual == visual_ && box == box_ && owner == owner_ && text_outset == text_outset_ && geometry() == px) return;
  assign_box_visual(visual_, visual); box_ = box; owner_ = owner; text_outset_ = text_outset; setGeometry(px); update();
}

void NvQtShadowWidget::paintEvent(QPaintEvent*) {
  QPainter p(this);
  const QRectF local = box_.translated(-QPointF(pos()));
  const bool cut = is_cutout_mask(visual_.mask_image_bytes);
  if (cut) { p.save(); apply_qt_cutout_clip(p, local, visual_.mask_image_bytes); }
  paint_box_outer_shadows(p, local, visual_);
  paint_outer_box_outline(p, QRectF(rect()), local, visual_);
  if (owner_ != nullptr && text_outset_ > 0.0) paint_outer_text_lines(p, QRectF(rect()), local, owner_->paint());
  if (cut) p.restore();
}

}  // namespace nv::qt
