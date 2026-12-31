// Transformed pointer picking, buttonless hover, mouse press/drag, and wheel retargeting for
// `NvQtWidget` (`QGraphicsEffect` transforms only paint; Qt's own widget picking uses layout rects).
#include <nv/qt/widget_internal.hpp>

#include <QApplication>
#include <QEnterEvent>
#include <QHoverEvent>
#include <QMouseEvent>
#include <QScrollArea>
#include <QScrollBar>
#include <QWheelEvent>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <cmath>
#include <vector>

namespace nv::qt {

namespace {

bool node_contains_local(const QtNodeView* nv, const QWidget* w, QPointF local) noexcept {
  const float bw = static_cast<float>(w->width()), bh = static_cast<float>(w->height());
  if (local.x() < 0.0 || local.y() < 0.0 || local.x() >= bw || local.y() >= bh) return false;
  if (nv != nullptr) {
    if (nv->visual.has_clip_path() &&
        !host::box_shape_contains_point(nv->visual.clip_path_bytes, static_cast<float>(local.x()),
                                        static_cast<float>(local.y()), bw, bh)) {
      return false;
    }
    if (nv->visual.has_border_shape() &&
        !host::box_shape_contains_point(nv->visual.border_shape_bytes, static_cast<float>(local.x()),
                                        static_cast<float>(local.y()), bw, bh)) {
      return false;
    }
  }
  return true;
}

QtNodeView* pick_widget_tree(const NvQtWidget::Impl& impl, QWidget* w, const host::Mat4& parent_mat,
                             QPointF surface_pos, QPointF* out_local) {
  if (w == nullptr || !w->isVisible()) return nullptr;
  if (dynamic_cast<const NvQtShadowWidget*>(w) != nullptr ||
      dynamic_cast<const NvQtForegroundWidget*>(w) != nullptr) {
    return nullptr;
  }
  QtNodeView* nv = nullptr;
  if (const QVariant id_var = w->property(kNodeIdProperty); id_var.isValid()) {
    nv = const_cast<NvQtWidget::Impl&>(impl).find(static_cast<uint32_t>(id_var.toULongLong()));
  }
  if (nv != nullptr && nv->display_none) return nullptr;
  const float bw = static_cast<float>(w->width()), bh = static_cast<float>(w->height());
  host::Mat4 own_mat = parent_mat * host::Mat4::translation(static_cast<float>(w->x()), static_cast<float>(w->y()));
  bool backface = false;
  bool preserve_3d = false;
  if (nv != nullptr) {
    if (nv->transform.has_transform_ops()) own_mat = own_mat * nv->transform.matrix_3d(bw, bh);
    if (nv->transform.is_backface_hidden() && own_mat.is_backface(bw * 0.5f, bh * 0.5f)) backface = true;
    preserve_3d = nv->transform.is_preserve_3d();
  }
  float ux = 0.0f, uy = 0.0f;
  const bool projected =
      own_mat.unproject_2d(static_cast<float>(surface_pos.x()), static_cast<float>(surface_pos.y()), ux, uy);
  const QPointF local(ux, uy);
  const bool clips_overflow = (nv != nullptr && (nv->clips || nv->scroll != nullptr)) ||
                              qobject_cast<const QScrollArea*>(w) != nullptr;
  const bool clips_box = clips_overflow || (nv != nullptr && nv->visual.has_clip_path());
  if (clips_box) {
    if (!projected || local.x() < 0.0 || local.y() < 0.0 || local.x() >= bw || local.y() >= bh) return nullptr;
  }
  if (clips_box && projected && nv != nullptr && nv->visual.has_clip_path() &&
      !host::box_shape_contains_point(nv->visual.clip_path_bytes, ux, uy, bw, bh)) {
    return nullptr;
  }
  if (clips_overflow && projected && nv != nullptr && nv->visual.has_border_shape() &&
      !host::box_shape_contains_point(nv->visual.border_shape_bytes, ux, uy, bw, bh)) {
    return nullptr;
  }
  host::Mat4 child_mat = preserve_3d ? own_mat : own_mat.flatten_z();
  if (nv != nullptr) {
    host::Mat4 persp{};
    if (nv->transform.child_perspective_matrix(0.0f, 0.0f, bw, bh, persp)) child_mat = child_mat * persp;
  }
  const QObjectList& kids = w->children();
  for (qsizetype i = kids.size(); i-- > 0;) {
    auto* cw = qobject_cast<QWidget*>(kids[i]);
    if (cw == nullptr) continue;
    if (QtNodeView* hit = pick_widget_tree(impl, cw, child_mat, surface_pos, out_local)) return hit;
  }
  if (nv != nullptr && projected && !backface && nv->visible && !nv->pointer_events_none &&
      !impl.is_subtree_disabled(nv) && node_contains_local(nv, w, local)) {
    if (out_local != nullptr) *out_local = local;
    return nv;
  }
  return nullptr;
}

QWidget* resolve_dest_widget(QtNodeView* picked, QPointF local, bool for_wheel, QPointF& out_local) {
  QWidget* dest = picked->widget;
  out_local = local;
  if (for_wheel && picked->scroll != nullptr && picked->scroll->viewport() != nullptr) {
    QWidget* vp = picked->scroll->viewport();
    out_local = vp->mapFrom(dest, local);
    return vp;
  }
  if (QWidget* leaf = dest->childAt(local.toPoint()); leaf != nullptr && leaf != dest &&
      dynamic_cast<const NvQtShadowWidget*>(leaf) == nullptr &&
      dynamic_cast<const NvQtForegroundWidget*>(leaf) == nullptr &&
      !leaf->property(kNodeIdProperty).isValid()) {
    out_local = leaf->mapFrom(dest, local);
    dest = leaf;
  }
  return dest;
}

}  // namespace

bool NvQtWidget::Impl::owns_native_pointer_at(float x, float y, const QWidget* target_widget) const noexcept {
  const auto check_chain = [&](const QWidget* start) noexcept -> bool {
    for (const QWidget* cur = start; cur != nullptr && cur != owner_; cur = cur->parentWidget()) {
      if (const QVariant id = cur->property(kNodeIdProperty); id.isValid()) {
        if (const QtNodeView* v = const_cast<Impl*>(this)->find(static_cast<uint32_t>(id.toULongLong()));
            v != nullptr && v->kind == NativeKind::NativeComponent &&
            native_components_.owns_native_pointer(v->primary_slot, v->id, v->widget)) return true;
      }
    }
    return false;
  };
  if (has_transformed_nodes()) { const QtNodeView* p = pick(QPointF(x, y)); return p != nullptr && check_chain(p->widget); }
  if (target_widget != nullptr && target_widget != owner_ && target_widget != content_root_) return check_chain(target_widget);
  uint32_t hit_id = 0u;
  auto* self = const_cast<Impl*>(this);
  if (self->session().runtime().hit_test_painted(x, y, &hit_id) == NV_RUNTIME_OK && hit_id != 0u) {
    if (const QtNodeView* v = self->find(hit_id); v != nullptr && check_chain(v->widget)) return true;
  }
  return false;
}

bool NvQtWidget::Impl::map_surface_to_view(const QtNodeView& target, QPointF surface_pos,
                                           QPointF& out_local) const noexcept {
  if (target.widget == nullptr || owner_ == nullptr) return false;
  std::vector<const QWidget*> chain;
  for (const QWidget* cur = target.widget; cur != nullptr && cur != owner_; cur = cur->parentWidget()) {
    chain.push_back(cur);
  }
  host::Mat4 mat = host::Mat4::identity();
  for (size_t i = chain.size(); i-- > 0u;) {
    const QWidget* cur = chain[i];
    const float bw = static_cast<float>(cur->width()), bh = static_cast<float>(cur->height());
    mat = mat * host::Mat4::translation(static_cast<float>(cur->x()), static_cast<float>(cur->y()));
    const QtNodeView* nv = nullptr;
    if (const QVariant id_var = cur->property(kNodeIdProperty); id_var.isValid()) {
      nv = const_cast<Impl*>(this)->find(static_cast<uint32_t>(id_var.toULongLong()));
    }
    if (nv != nullptr && nv->transform.has_transform_ops()) mat = mat * nv->transform.matrix_3d(bw, bh);
    if (nv != nullptr && nv->transform.is_backface_hidden() && mat.is_backface(bw * 0.5f, bh * 0.5f)) return false;
    if (i > 0u && nv != nullptr) {
      if (!nv->transform.is_preserve_3d()) mat = mat.flatten_z();
      host::Mat4 persp{};
      if (nv->transform.child_perspective_matrix(0.0f, 0.0f, bw, bh, persp)) mat = mat * persp;
    }
  }
  float ux = 0.0f, uy = 0.0f;
  if (!mat.unproject_2d(static_cast<float>(surface_pos.x()), static_cast<float>(surface_pos.y()), ux, uy)) return false;
  out_local = QPointF(ux, uy);
  return true;
}

QtNodeView* NvQtWidget::Impl::pick(QPointF surface_pos, QPointF* out_local) const {
  if (owner_ == nullptr) return nullptr;
  const host::TopLayerPolicy policy = tree_.top_layer();
  for (size_t i = open_overlays_.size(); i-- > 0u;) {
    QtNodeView* ov = open_overlays_[i];
    if (ov != nullptr && ov->widget != nullptr) {
      if (QtNodeView* hit = pick_widget_tree(*this, ov->widget, host::Mat4::identity(), surface_pos, out_local)) {
        return hit;
      }
    }
    if (i < policy.overlays().size() && host::overlay_blocks_input(policy.overlays()[i])) return nullptr;
  }
  if (content_root_ == nullptr || content_root_->property(kInertProperty).toBool()) return nullptr;
  return pick_widget_tree(*this, content_root_, host::Mat4::identity(), surface_pos, out_local);
}

void NvQtWidget::Impl::clear_transformed_hover() {
  QPointer<QWidget> prev_q = transformed_hover_widget_;
  transformed_hover_widget_.clear();
  if (prev_q.isNull() || prev_q == owner_) return;
  QEvent leave_ev(QEvent::Leave);
  QApplication::sendEvent(prev_q.data(), &leave_ev);
  if (!prev_q.isNull() && prev_q->testAttribute(Qt::WA_Hover)) {
    QHoverEvent h_leave(QEvent::HoverLeave, QPointF(-1.0, -1.0), QPointF(-1.0, -1.0), QPointF(-1.0, -1.0));
    QApplication::sendEvent(prev_q.data(), &h_leave);
  }
}

void NvQtWidget::Impl::update_transformed_hover(QPointF surface_pos) {
  QPointF local;
  QtNodeView* picked = pick(surface_pos, &local);
  QPointF dest_local;
  QWidget* dest = (picked != nullptr && picked->widget != nullptr)
                      ? resolve_dest_widget(picked, local, false, dest_local)
                      : nullptr;
  if (dest == owner_) dest = nullptr;
  QPointer<QWidget> prev_q = transformed_hover_widget_;
  QPointer<QWidget> dest_q = dest;
  const QPointF global_pos = owner_ != nullptr ? owner_->mapToGlobal(surface_pos) : surface_pos;
  if (!prev_q.isNull() && prev_q != dest_q) {
    QEvent leave_ev(QEvent::Leave);
    QApplication::sendEvent(prev_q.data(), &leave_ev);
    if (!prev_q.isNull() && prev_q->testAttribute(Qt::WA_Hover)) {
      QHoverEvent h_leave(QEvent::HoverLeave, QPointF(-1.0, -1.0), global_pos, QPointF(-1.0, -1.0));
      QApplication::sendEvent(prev_q.data(), &h_leave);
    }
  }
  if (dest_q.isNull()) {
    transformed_hover_widget_.clear();
    return;
  }
  transformed_hover_widget_ = dest_q;
  if (prev_q != dest_q) {
    QEnterEvent enter_ev(dest_local, surface_pos, global_pos);
    QApplication::sendEvent(dest_q.data(), &enter_ev);
    if (!dest_q.isNull() && dest_q->testAttribute(Qt::WA_Hover)) {
      QHoverEvent h_enter(QEvent::HoverEnter, dest_local, global_pos, dest_local);
      QApplication::sendEvent(dest_q.data(), &h_enter);
    }
  } else if (dest_q->testAttribute(Qt::WA_Hover)) {
    QHoverEvent h_move(QEvent::HoverMove, dest_local, global_pos, dest_local);
    QApplication::sendEvent(dest_q.data(), &h_move);
  }
}

bool NvQtWidget::Impl::retarget_transformed_mouse(QWidget* target, QMouseEvent* me, QPointF surface_pos,
                                                  bool update_hover) {
  if (retargeting_mouse_) return false;
  if (!has_transformed_nodes()) {
    if (!transformed_mouse_grab_.isNull()) transformed_mouse_grab_.clear();
    if (!transformed_hover_widget_.isNull()) clear_transformed_hover();
    return false;
  }
  const QEvent::Type t = me->type();
  if (t == QEvent::MouseButtonPress || t == QEvent::MouseButtonDblClick) {
    transformed_mouse_grab_.clear();
    QPointF local;
    QtNodeView* picked = pick(surface_pos, &local);
    if (picked == nullptr || picked->widget == nullptr) {
      if (target != owner_ && target != content_root_) { me->accept(); return true; }
      return false;
    }
    QPointF dest_local;
    QWidget* dest = resolve_dest_widget(picked, local, false, dest_local);
    if (dest == target && (dest_local - me->position()).manhattanLength() <= 0.5) return false;
    transformed_mouse_grab_ = dest;
    QMouseEvent synth(t, dest_local, me->globalPosition(), me->button(), me->buttons(), me->modifiers());
    host::ScopedBoolFlag guard(retargeting_mouse_);
    QApplication::sendEvent(dest, &synth);
    me->accept();
    return true;
  }
  QWidget* grab = transformed_mouse_grab_.data();
  if (grab == nullptr) {
    if (t != QEvent::MouseMove) return false;
    if (update_hover) update_transformed_hover(surface_pos);
    QPointF local;
    QtNodeView* picked = pick(surface_pos, &local);
    if (picked == nullptr || picked->widget == nullptr) {
      if (target != owner_ && target != content_root_) { me->accept(); return true; }
      return false;
    }
    QPointF dest_local;
    QWidget* dest = resolve_dest_widget(picked, local, false, dest_local);
    if (dest == target && (dest_local - me->position()).manhattanLength() <= 0.5) return false;
    QMouseEvent synth(t, dest_local, me->globalPosition(), me->button(), me->buttons(), me->modifiers());
    host::ScopedBoolFlag guard(retargeting_mouse_);
    QApplication::sendEvent(dest, &synth);
    me->accept();
    return true;
  }
  if (t == QEvent::MouseButtonRelease) transformed_mouse_grab_.clear();
  QPointF dest_local = me->position();
  if (const QtNodeView* gv = find(node_id_at_or_above(grab)); gv != nullptr && gv->widget != nullptr) {
    QPointF node_local;
    if (map_surface_to_view(*gv, surface_pos, node_local)) {
      dest_local = grab == gv->widget ? node_local : grab->mapFrom(gv->widget, node_local);
    }
  }
  QMouseEvent synth(t, dest_local, me->globalPosition(), me->button(), me->buttons(), me->modifiers());
  host::ScopedBoolFlag guard(retargeting_mouse_);
  QApplication::sendEvent(grab, &synth);
  me->accept();
  return true;
}

bool NvQtWidget::Impl::retarget_transformed_wheel(QWidget* target, QWheelEvent* we, QPointF surface_pos) {
  if (retargeting_wheel_ || !has_transformed_nodes()) return false;
  QPointF local;
  QtNodeView* picked = pick(surface_pos, &local);
  if (picked == nullptr || picked->widget == nullptr) {
    if (target != owner_ && target != content_root_) { we->accept(); return true; }
    return false;
  }
  QPointF dest_local;
  QWidget* dest = resolve_dest_widget(picked, local, true, dest_local);
  if (dest == target && (dest_local - we->position()).manhattanLength() <= 0.5) return false;
  QPointer<QWidget> dest_q(dest);
  std::vector<QPointer<QWidget>> chain;
  chain.emplace_back(dest);
  int depth = 0;
  for (const QtNodeView* anc = logical_parent_of(picked); anc != nullptr && depth < 512;
       anc = logical_parent_of(anc), ++depth) {
    if (is_subtree_disabled(anc) || anc->widget == nullptr) continue;
    QWidget* aw = (anc->scroll != nullptr && anc->scroll->viewport() != nullptr) ? anc->scroll->viewport() : anc->widget;
    if (aw != dest && aw != owner_) chain.emplace_back(aw);
  }
  host::ScopedBoolFlag guard(retargeting_wheel_);
  for (const QPointer<QWidget>& cur_q : chain) {
    if (cur_q.isNull()) continue;
    const QPointF cur_local = cur_q == dest_q ? dest_local
        : (!dest_q.isNull() && cur_q->isAncestorOf(dest_q.data()) ? dest_q->mapTo(cur_q.data(), dest_local)
                                                                  : cur_q->mapFrom(owner_, surface_pos));
    QWheelEvent synth(cur_local, we->globalPosition(), we->pixelDelta(), we->angleDelta(), we->buttons(),
                      we->modifiers(), we->phase(), we->inverted(), we->source(), we->pointingDevice());
    synth.ignore();
    QApplication::sendEvent(cur_q.data(), &synth);
    if (synth.isAccepted()) {
      we->accept();
      return true;
    }
  }
  we->ignore();
  return true;
}

static void restore_keyboard_scroll(const NvQtWidget::Impl::SavedKeyboardScroll& rec) {
  QScrollBar* bar = !rec.area.isNull() ? rec.area->verticalScrollBar() : nullptr;
  if (bar == nullptr) return;
  const int cur = bar->value();
  const int target = host::keyboard_reveal_restore_target<int>(cur, rec.saved_y, rec.last_revealed_y, bar->minimum(),
                                                               bar->maximum(), 1);
  if (target != cur) bar->setValue(target);
}

void NvQtWidget::Impl::on_keyboard_reveal_restore() {
  if (saved_keyboard_scrolls_.empty()) return;
  const auto alive = alive_token();
  for (const auto& rec : std::exchange(saved_keyboard_scrolls_, {})) {
    if (!alive->load(std::memory_order_acquire)) return;
    restore_keyboard_scroll(rec);
  }
}

bool NvQtWidget::Impl::on_keyboard_reveal_requested(float keyboard_height_dp, bool os_adjusts_resize) {
  if (owner_ == nullptr) return false;
  const float surface_h = owner_->height() > 0 ? static_cast<float>(owner_->height()) : config().height;
  const float limit_y = keyboard_reveal_limit(surface_h, keyboard_height_dp, true, os_adjusts_resize);
  if (!std::isfinite(limit_y)) return false;

  QWidget* focused = owner_->focusWidget();
  if (focused == nullptr || !owner_->isAncestorOf(focused)) {
    QtNodeView* fv = focused_node() != 0u ? find(focused_node()) : nullptr;
    focused = fv != nullptr ? fv->widget : nullptr;
  }
  if (focused == nullptr || focused == owner_) return false;

  const float owner_global_y = static_cast<float>(owner_->mapToGlobal(QPoint(0, 0)).y());
  const float limit_global_y = owner_global_y + limit_y;
  float target_top = static_cast<float>(focused->mapToGlobal(QPoint(0, 0)).y());
  float target_bottom = target_top + static_cast<float>(focused->height());

  std::vector<QPointer<QScrollArea>> active_areas;
  for (QWidget* p = focused->parentWidget(); p != nullptr; p = p->parentWidget()) {
    if (const uint32_t nid = node_id_at_or_above(p); nid != 0u) {
      if (const QtNodeView* nv = find(nid); nv != nullptr && nv->top_layer && nv->widget == p) break;
    }
    if (auto* sa = qobject_cast<QScrollArea*>(p)) {
      if (const uint32_t nid = node_id_at_or_above(sa); nid != 0u) {
        if (const QtNodeView* nv = find(nid);
            nv != nullptr && nv->scroll == sa && nv->axes == NV_SCROLL_AXES_HORIZONTAL) {
          continue;
        }
      }
      active_areas.emplace_back(sa);
    }
  }
  const auto alive = alive_token();
  const auto stale_scrolls = host::extract_stale_keyboard_scrolls(saved_keyboard_scrolls_, [&](const auto& rec) {
    QScrollArea* prev = rec.area.data();
    return prev != nullptr &&
           std::any_of(active_areas.begin(), active_areas.end(), [prev](const auto& a) { return a.data() == prev; });
  });
  for (const auto& rec : stale_scrolls) {
    if (!alive->load(std::memory_order_acquire)) return false;
    restore_keyboard_scroll(rec);
  }

  bool scrolled_any = false;
  for (const QPointer<QScrollArea>& sa : active_areas) {
    if (!alive->load(std::memory_order_acquire)) return scrolled_any;
    if (sa.isNull()) continue;
    QScrollBar* bar = sa->verticalScrollBar();
    QWidget* vp = sa->viewport();
    if (bar == nullptr || vp == nullptr || bar->maximum() <= bar->minimum()) continue;
    const float vp_top = static_cast<float>(vp->mapToGlobal(QPoint(0, 0)).y());
    const float vp_bottom = vp_top + static_cast<float>(vp->height());
    const float eff_bottom = std::min(vp_bottom, limit_global_y);
    if (eff_bottom <= vp_top) continue;
    const float dy = reveal_delta(target_top, target_bottom, vp_top, eff_bottom);
    if (std::abs(dy) <= 0.5f) continue;
    const int prev_y = bar->value();
    const int next_y = std::clamp(prev_y + static_cast<int>(std::lround(dy)), bar->minimum(), bar->maximum());
    if (next_y == prev_y) continue;
    auto it = std::find_if(saved_keyboard_scrolls_.begin(), saved_keyboard_scrolls_.end(),
                           [&sa](const SavedKeyboardScroll& r) { return r.area == sa; });
    if (it == saved_keyboard_scrolls_.end()) saved_keyboard_scrolls_.push_back({sa, prev_y, next_y});
    else it->last_revealed_y = next_y;
    const QPointer<QScrollBar> bar_ptr(bar);
    bar->setValue(next_y);
    if (!alive->load(std::memory_order_acquire)) return true;
    const int after_y = !bar_ptr.isNull() ? bar_ptr->value() : next_y;
    const float actual = static_cast<float>(after_y - prev_y);
    target_top -= actual;
    target_bottom -= actual;
    scrolled_any = true;
  }
  return scrolled_any;
}

}  // namespace nv::qt
