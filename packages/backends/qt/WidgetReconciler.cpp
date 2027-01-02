// `RetainedTree` adapter of `NvQtWidget`: node views created, updated, re-parented, stacked
// and destroyed in O(changed), plus the per-kind bindings (visuals, content, inputs, scroll).
#include <nv/qt/widget_internal.hpp>

#include <QGraphicsEffect>
#include <QMouseEvent>
#include <QPainter>
#include <QScrollArea>
#include <QScrollBar>
#include <QTimer>
#include <QWheelEvent>

#include <nv/host/interactive_control.hpp>
#include <nv/host/scroll_snap.hpp>

#include <algorithm>
#include <cmath>
#include <string>

namespace nv::qt {

namespace {

constexpr int kScrollSettleMs = 60;

class NvQtFadingEdgeEffect final : public QGraphicsEffect {
 public:
  explicit NvQtFadingEdgeEffect(QtNodeView* view, QObject* parent = nullptr) : QGraphicsEffect(parent), view_(view) {}

 protected:
  void draw(QPainter* painter) override {
    QPoint offset;
    const QPixmap src = sourcePixmap(Qt::LogicalCoordinates, &offset, NoPad);
    if (src.isNull()) return;
    if (view_ == nullptr || view_->scroll == nullptr || !(view_->fading_edge_length > 0.0f)) {
      painter->drawPixmap(offset, src);
      return;
    }
    if (scratch_.size() != src.size() || scratch_.format() != QImage::Format_ARGB32_Premultiplied)
      scratch_ = QImage(src.size(), QImage::Format_ARGB32_Premultiplied);
    scratch_.setDevicePixelRatio(src.devicePixelRatio());
    {
      QPainter bp(&scratch_);
      bp.setCompositionMode(QPainter::CompositionMode_Source); bp.drawPixmap(QPointF(0.0, 0.0), src);
      bp.setCompositionMode(QPainter::CompositionMode_SourceOver);
      const QWidget *vp = view_->scroll->viewport(), *inner = view_->scroll->widget();
      const QSizeF vp_size = vp != nullptr ? QSizeF(vp->size()) : QSizeF(src.size()) / scratch_.devicePixelRatio();
      QScrollBar* hbar = view_->scroll->horizontalScrollBar();
      const float cx = host::native_scroll_x_to_core(static_cast<float>(hbar->value()), static_cast<float>(hbar->maximum()), view_->is_rtl);
      bp.translate(-offset);
      paint_fading_edges(bp, QRectF(QPointF(0, 0), vp_size), view_->axes, view_->fading_edge_length,
                         QPointF(cx, view_->scroll->verticalScrollBar()->value()), inner ? QSizeF(inner->size()) : vp_size, view_->is_rtl);
    }
    painter->drawImage(offset, scratch_);
  }

 private:
  QtNodeView* view_;
  QImage scratch_;
};

class NvQtOverscrollFilter final : public QObject {
 public:
  NvQtOverscrollFilter(QtNodeView* view, QObject* parent) : QObject(parent), view_(view) {}

  bool eventFilter(QObject*, QEvent* event) override {
    if (event->type() != QEvent::Wheel || view_ == nullptr || view_->scroll == nullptr) return false;
    auto* we = static_cast<QWheelEvent*>(event);
    const QPointF d = !we->pixelDelta().isNull() ? QPointF(we->pixelDelta()) : QPointF(we->angleDelta());
    const bool allow_x = view_->axes == NV_SCROLL_AXES_HORIZONTAL || view_->axes == NV_SCROLL_AXES_BOTH;
    const bool allow_y = view_->axes == NV_SCROLL_AXES_VERTICAL || view_->axes == NV_SCROLL_AXES_BOTH;
    QScrollBar* hbar = view_->scroll->horizontalScrollBar();
    QScrollBar* vbar = view_->scroll->verticalScrollBar();
    // Positive Qt delta scrolls toward minimum (up/left); negative toward maximum (down/right).
    const auto can_scroll = [](QScrollBar* bar, qreal delta) {
      if (bar == nullptr || std::abs(delta) <= 1e-4) return false;
      return (delta > 0.0 && bar->value() > bar->minimum()) || (delta < 0.0 && bar->value() < bar->maximum());
    };
    if ((allow_x && can_scroll(hbar, d.x())) || (allow_y && can_scroll(vbar, d.y()))) {
      if (view_->wants_scroll_prepare && view_->host != nullptr) {
        const QWidget* vp = view_->scroll->viewport();
        const QWidget* inner = view_->scroll->widget();
        const float vp_w = vp != nullptr && vp->width() > 0 ? static_cast<float>(vp->width()) : view_->local.width;
        const float vp_h = vp != nullptr && vp->height() > 0 ? static_cast<float>(vp->height()) : view_->local.height;
        const float cw = std::max(vp_w, inner != nullptr ? static_cast<float>(inner->width()) : vp_w);
        const float ch = std::max(vp_h, inner != nullptr ? static_cast<float>(inner->height()) : vp_h);
        const float cur_x = hbar != nullptr ? static_cast<float>(hbar->value()) : 0.0f;
        const float cur_y = vbar != nullptr ? static_cast<float>(vbar->value()) : 0.0f;
        const float px_dx = !we->pixelDelta().isNull() ? static_cast<float>(-we->pixelDelta().x())
                                                       : static_cast<float>(-we->angleDelta().x()) * (48.0f / 120.0f);
        const float px_dy = !we->pixelDelta().isNull() ? static_cast<float>(-we->pixelDelta().y())
                                                       : static_cast<float>(-we->angleDelta().y()) * (48.0f / 120.0f);
        host::ScrollPrepareRect prep{};
        if (host::scroll_prepare_rect(view_->axes, cur_x, cur_y, vp_w, vp_h, cw, ch, px_dx, px_dy, prep)) {
          (void)view_->host->dispatch_scroll_prepare(view_->id, prep.x, prep.y, prep.width, prep.height);
        }
      }
      return false;
    }
    const auto at_edge = [](QScrollBar* bar, qreal delta) {
      if (bar == nullptr || std::abs(delta) <= 1e-4) return false;
      return (delta > 0.0 && bar->value() <= bar->minimum()) || (delta < 0.0 && bar->value() >= bar->maximum());
    };
    const bool block_x = allow_x && view_->overscroll_behavior_x != NV_OVERSCROLL_BEHAVIOR_AUTO && at_edge(hbar, d.x());
    const bool block_y = allow_y && view_->overscroll_behavior_y != NV_OVERSCROLL_BEHAVIOR_AUTO && at_edge(vbar, d.y());
    if (block_x || block_y) { we->accept(); return true; }
    return false;
  }

 private:
  QtNodeView* view_;
};

}  // namespace

// --- Hooks from the node widgets ---------------------------------------------------------------

void view_activate(QtNodeView* view, QPointF pos) {
  if (view == nullptr || view->sem.disabled) return;
  const uint32_t id = view->id;
  const bool wants_press = view->wants_press;
  (void)view->host->activate(id, wants_press, static_cast<float>(pos.x()), static_cast<float>(pos.y()));
}

void view_hover(QtNodeView* view, NvInteractionEvent kind, QPointF pos) {
  if (view == nullptr || view->sem.disabled || view->pointer_events_none) return;
  if (kind == NV_INTERACTION_EVENT_POINTER_ENTER || kind == NV_INTERACTION_EVENT_POINTER_LEAVE) {
    const bool enter = kind == NV_INTERACTION_EVENT_POINTER_ENTER;
    if (view->hovered == enter) return;
    view->hovered = enter;
  }
  if ((view->interaction_events & host::event_set_bit(kind)) == 0u) return;
  (void)view->host->dispatch_pointer(view->id, kind, static_cast<float>(pos.x()), static_cast<float>(pos.y()));
}

void view_focus(QtNodeView* view, bool focused) {
  if (view == nullptr || !view->sem.focusable || view->host->suppressing_native_focus_) return;
  if (focused && view->host->virtual_focused_node_ != 0u) view->host->clear_virtual_focus();
  const auto alive = view->host->alive_token();
  auto* host = view->host;
  (void)host->dispatch_focus(view->id, focused);
  if (focused && alive->load(std::memory_order_acquire)) (void)host->reveal_focused_above_keyboard();
}

uint32_t key_flags_for(const QtNodeView* view, uint32_t focused_id, NvInteractionEvent kind, uint32_t base, bool composing) {
  if (kind != NV_INTERACTION_EVENT_KEY_DOWN || composing || (base & NV_EVENT_FLAG_IN_TEXT_INPUT) != 0u ||
      focused_id == 0u || view->host->runtime_session() == nullptr) return base;
  auto g = view->host->runtime_session()->acquire_scene();
  return (g && host::is_interactive_activation_node(g->reader(), focused_id)) ? (base | NV_EVENT_FLAG_IN_INTERACTIVE_CONTROL) : base;
}

bool view_key(QtNodeView* view, NvInteractionEvent kind, const QKeyEvent& event, bool composing,
              uint32_t* out_disposition) {
  if (out_disposition != nullptr) *out_disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
  if (view == nullptr || view->host->is_subtree_disabled(view)) return false;
  const uint32_t bit = host::event_set_bit(kind);
  const bool in_text = view->kind == NativeKind::NativeComponent &&
                       view->host->native_components_.captures_text_keys(view->primary_slot, view->widget);
  if (view->host->virtual_focused_node_ != 0u) {
    const MappedQtKey mapped = map_qt_key(event, composing);
    if (mapped.key.empty()) return false;
    const uint32_t vf = view->host->virtual_focused_node_;
    const QtNodeView* vv = view->host->find(vf);
    const bool listened = vv != nullptr && !view->host->is_subtree_disabled(vv) && (vv->interaction_events & bit) != 0u;
    const uint32_t kflags = key_flags_for(view, vf, kind, mapped.flags, composing);
    return view->host->dispatch_key_ex(vf, kind, mapped.key, mapped.code, kflags, mapped.key_code, out_disposition) || listened;
  }
  if (const QWidget* fw = view->widget->window()->focusWidget();
      fw != nullptr && view->widget->isAncestorOf(fw) && node_id_at_or_above(fw) != view->id) return false;
  const MappedQtKey mapped = map_qt_key(event, composing);
  if (mapped.key.empty()) return false;
  const uint32_t kflags = key_flags_for(view, view->id, kind, mapped.flags | (in_text ? NV_EVENT_FLAG_IN_TEXT_INPUT : 0u), composing);
  uint32_t target = kind == NV_INTERACTION_EVENT_KEY_DOWN && host::is_close_request_key(mapped.key) ? view->id : 0u;
  bool listener_owned = false;
  for (const QtNodeView* c = view; c != nullptr; c = view->host->logical_parent_of(c)) {
    if (c->sem.disabled) return false;
    if ((c->interaction_events & bit) != 0u) { target = c->id; listener_owned = true; break; }
  }
  return target != 0u && (view->host->dispatch_key_ex(target, kind, mapped.key, mapped.code, kflags, mapped.key_code, out_disposition) || listener_owned);
}

void NvQtWidget::Impl::update_native_semantics(uint32_t node_id, const std::function<void(NodeSemantics&)>& fn) {
  QtNodeView* v = find(node_id);
  if (v == nullptr || !fn) return;
  const NodeSemantics before = v->sem;
  fn(v->sem);
  if (v->sem == before) return;
  if (v->synced) notify_semantics_change(v->widget, before, v->sem);
  v->widget->setEnabled(v->stacking_host_id != 0u ? !is_subtree_disabled(v) : !v->sem.disabled);
  if (before.disabled != v->sem.disabled && !promoted_nodes_.empty()) sync_promoted_disabled_states();
  if (v->frame == nullptr) {
    v->widget->setAccessibleName(v->sem.label);
    v->widget->setAccessibleDescription(v->sem.hint);
  }
}

void NvQtWidget::Impl::forward_native_hover(uint32_t node_id, NvInteractionEvent kind, QPointF pos) {
  if (QtNodeView* v = find(node_id)) view_hover(v, kind, pos);
}
void NvQtWidget::Impl::forward_native_focus(uint32_t node_id, bool focused) {
  if (QtNodeView* v = find(node_id)) view_focus(v, focused);
}
bool NvQtWidget::Impl::forward_native_key(uint32_t node_id, NvInteractionEvent kind, const QKeyEvent& event, bool composing) {
  QtNodeView* v = find(node_id);
  if (v == nullptr) return false;
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  (void)view_key(v, kind, event, composing, &disp);
  return host::key_default_prevented(disp);
}

void NvQtWidget::Impl::on_native_scroll(QtNodeView& v) {
  if (v.fading_edge_length > 0.0f && v.scroll != nullptr) v.scroll->viewport()->update();
  if (v.scroll == nullptr) return;
  QScrollBar* hbar = v.scroll->horizontalScrollBar();
  QScrollBar* vbar = v.scroll->verticalScrollBar();
  const float cx = host::native_scroll_x_to_core(static_cast<float>(hbar->value()), static_cast<float>(hbar->maximum()), v.is_rtl);
  const float cy = static_cast<float>(vbar->value());
  update_sticky_for_scroller(v.id, cx, cy);
  if (v.scrolling_programmatically) { if (v.scroll_settle_timer != nullptr) v.scroll_settle_timer->stop(); return; }
  const uint32_t id = v.id;
  const bool snapping = v.has_scroll_snap();
  const QWidget* inner = v.scroll->widget();
  const auto alive = alive_token();
  (void)dispatch_scroll(id, cx, cy, static_cast<float>(inner->width()), static_cast<float>(inner->height()));
  if (!alive->load(std::memory_order_acquire) || !snapping) return;
  if (QtNodeView* cur = find(id); cur != nullptr && cur->scroll != nullptr && cur->has_scroll_snap() &&
      !cur->sem.disabled && cur->widget->isEnabled() && cur->scroll_settle_timer != nullptr) {
    cur->scroll_settle_timer->start(kScrollSettleMs);
  }
}

void NvQtWidget::Impl::on_scroll_settled(uint32_t node_id) {
  if (syncing()) return;
  QtNodeView* v = find(node_id);
  if (v == nullptr || v->scroll == nullptr || !v->has_scroll_snap() || v->sem.disabled || !v->widget->isEnabled()) return;
  const bool has_item_snap = v->scroll_snap_axis != NV_SCROLL_SNAP_AXIS_NONE;
  QScrollBar* hbar = v->scroll->horizontalScrollBar();
  QScrollBar* vbar = v->scroll->verticalScrollBar();
  if (hbar->isSliderDown() || vbar->isSliderDown()) {
    if (v->scroll_settle_timer != nullptr) v->scroll_settle_timer->start(kScrollSettleMs);
    return;
  }
  const QWidget* vp = v->scroll->viewport();
  const QWidget* inner = v->scroll->widget();
  const float vp_w = vp != nullptr && vp->width() > 0 ? static_cast<float>(vp->width()) : v->local.width;
  const float vp_h = vp != nullptr && vp->height() > 0 ? static_cast<float>(vp->height()) : v->local.height;
  const float cw = std::max(vp_w, inner != nullptr ? static_cast<float>(inner->width()) : vp_w);
  const float ch = std::max(vp_h, inner != nullptr ? static_cast<float>(inner->height()) : vp_h);
  const float cur_x = host::native_scroll_x_to_core(static_cast<float>(hbar->value()), static_cast<float>(hbar->maximum()), v->is_rtl);
  const float cur_y = static_cast<float>(vbar->value());
  const host::SceneScrollSnapResult snap = host::resolve_session_scroll_snap(
      session().runtime(), node_id, cur_x, cur_y, cur_x, cur_y, 0.0f, 0.0f, vp_w, vp_h, cw, ch);
  const auto alive = alive_token();
  if (std::abs(snap.x - cur_x) > 0.5f || std::abs(snap.y - cur_y) > 0.5f) {
    {
      host::ScopedBoolFlag guard(v->scrolling_programmatically);
      hbar->setValue(static_cast<int>(std::lround(host::core_scroll_x_to_native(snap.x, float(hbar->maximum()), v->is_rtl))));
      vbar->setValue(static_cast<int>(std::lround(std::clamp(snap.y, 0.0f, float(vbar->maximum())))));
    }
    update_sticky_for_scroller(node_id, snap.x, snap.y);
    (void)dispatch_scroll(node_id, snap.x, snap.y, cw, ch);
    if (!alive->load(std::memory_order_acquire)) return;
    v = find(node_id);
  }
  if (v != nullptr && v->scroll != nullptr && (v->scroll_paging || (has_item_snap && snap.snapped())) &&
      v->wants_scroll_snap && !v->sem.disabled && v->widget->isEnabled()) {
    (void)dispatch_scroll_snap(node_id, snap.x, snap.y, cw, ch, snap.item_index_plus_one);
  }
}

// --- Adapter -----------------------------------------------------------------------------------


QtNodeView* NvQtWidget::Impl::Adapter::create(const host::NodeData& node) {
  auto* v = new QtNodeView();
  v->host = host;
  v->id = node.id;
  const NvNodeRow* row = host->active_scene() != nullptr ? host->active_scene()->reader().row(node.index) : nullptr;
  const bool realizing_paint = row != nullptr && host->paint_components().has_realizing_paint(row->primary_slot);
  v->kind = core_native_kind(node, realizing_paint);
  switch (v->kind) {
    case NativeKind::Node:
      v->frame = new NvQtNodeWidget(v, nullptr);
      v->widget = v->content = v->frame;
      break;
    case NativeKind::Scroll: {
      v->frame = new NvQtNodeWidget(v, nullptr);
      v->widget = v->frame;
      v->scroll = new QScrollArea(v->frame);
      v->scroll->setFrameShape(QFrame::NoFrame);
      v->scroll->setWidgetResizable(false);
      v->scroll->setAutoFillBackground(false);
      v->scroll->viewport()->setAutoFillBackground(false);
      v->content = new QWidget();
      v->content->setAutoFillBackground(false);
      v->scroll->setWidget(v->content);
      v->scroll_settle_timer = new QTimer(v->scroll);
      v->scroll_settle_timer->setSingleShot(true);
      v->scroll_settle_timer->setInterval(kScrollSettleMs);
      QObject::connect(v->scroll_settle_timer, &QTimer::timeout, v->scroll,
                       [h = host, id = v->id]() { h->on_scroll_settled(id); });
      for (QScrollBar* bar : {v->scroll->horizontalScrollBar(), v->scroll->verticalScrollBar()}) {
        QObject::connect(bar, &QScrollBar::valueChanged, v->scroll, [h = host, v](int) { h->on_native_scroll(*v); });
        QObject::connect(bar, &QScrollBar::sliderReleased, v->scroll, [v]() {
          if (v->has_scroll_snap() && v->scroll_settle_timer != nullptr) v->scroll_settle_timer->start(0);
        });
      }
      v->scroll->viewport()->installEventFilter(new NvQtOverscrollFilter(v, v->scroll));
      v->content->setProperty(kScrollOwnerProperty, QVariant::fromValue(reinterpret_cast<quintptr>(v)));
      host->scroll_dirty_.insert(v);
      break;
    }
    case NativeKind::NativeComponent: break;
  }
  v->widget->setProperty(kNodeIdProperty, QVariant::fromValue<qulonglong>(node.id));
  return v;
}

void NvQtWidget::Impl::Adapter::update(QtNodeView*& v, const host::NodeData& node) {
  ++host->reconcile_update_count_;
  host->update_geometry(*v, node);
  host->update_visual(*v, node);
  if (v->frame != nullptr) host->update_content(*v, node);
  if (v->scroll != nullptr) host->update_scroll(*v, node);
  v->dom_id.assign(node.debug_id.id);
  host->update_interaction(*v, node);
  host->apply_semantics(*v, node);
  v->synced = true;
}

void NvQtWidget::Impl::Adapter::move(QtNodeView*& v, const host::NodeGeometry& node) {
  ++host->reconcile_move_count_;
  host->place(*v, node);
  host->apply_box(*v, node);
  sync_layer_effect(*v);  // the transform's origin follows the box, the shadow's its new position
  if (v->kind == NativeKind::NativeComponent) {
    if (auto* native = host->native_components_.native_for_slot(v->primary_slot)) {
      QtWidgetSyncContext ctx{host->content_root_, host};
      native->move(ctx, v->widget, node);
    }
  }
}

void NvQtWidget::Impl::Adapter::update_root(const host::NodeData& node) {
  const QColor bg = resolve_background_color(
      node.visual.background, host->scene_resource(node.visual.background_fill, host::kBackgroundFillKind));
  if (bg != host->root_background_) {
    host->root_background_ = bg;
    host->owner_->update();
  }
  NodeSemantics sem = node_semantics(node);
  const bool was_synced = host->root_synced_;
  if (!was_synced || !(sem == host->root_sem_)) {
    const NodeSemantics before = std::move(host->root_sem_);
    host->root_sem_ = std::move(sem);
    host->root_synced_ = true;
    if (was_synced) notify_semantics_change(host->owner_, before, host->root_sem_);
  }
  if (host->content_root_ != nullptr) {
    host->content_root_->setEnabled(!host->root_sem_.disabled);
  }
  host->sync_ordered_container(node.index, host->root_ordered_container_, host->root_ordered_known_);
  if (!host->promoted_nodes_.empty()) host->sync_promoted_disabled_states();
}

void NvQtWidget::Impl::Adapter::destroy(uint32_t id, QtNodeView*& v) {
  if (v != nullptr && v->scroll_settle_timer != nullptr) v->scroll_settle_timer->stop();
  if (v != nullptr && v->scroll != nullptr && v->scroll->viewport() != nullptr) {
    v->scroll->viewport()->setGraphicsEffect(nullptr);
  }
  host->sticky_index_.erase(id);
  host->forget_stacking_node(id, v);
  host->mark_stacking_dirty();
  QWidget* w = detach_unmounted(id, v);
  if (w == nullptr) return;
  if (host->tearing_down_) delete w; else w->deleteLater();
}

void NvQtWidget::Impl::Adapter::set_children(const host::NodeGeometry&, QtNodeView** parent_view,
                                              std::span<QtNodeView** const> kids) {
  QWidget* container = parent_view != nullptr ? (*parent_view)->content : host->content_root_;
  std::unordered_set<const QWidget*> wanted;
  for (uint32_t i = 0; i < kids.size(); ++i) {
    QtNodeView* k = *kids[i];
    k->order = i;
    if (k->stacking_host_id != 0u) continue;
    wanted.insert(k->widget);
    if (k->widget->parentWidget() != container) {
      k->widget->setParent(container);
      if (k->shadow != nullptr) k->shadow->setParent(container);
    }
    place_node_widget(*k);
    k->widget->setVisible(k->widget_shown());
    if (k->shadow != nullptr) k->shadow->setVisible(k->visible);
  }
  if (const uint32_t host_id = parent_view != nullptr ? (*parent_view)->id
      : (host->active_scene() != nullptr ? host->active_scene()->reader().node_id(host::kRootIndex) : 0u); host_id != 0u) {
    if (const auto pit = host->promoted_by_host_.find(host_id); pit != host->promoted_by_host_.end()) {
      for (const uint32_t pid : pit->second) {
        if (QtNodeView* pv = host->find(pid); pv != nullptr && pv->stacking_host_id == host_id && pv->widget != nullptr) {
          wanted.insert(pv->widget);
        }
      }
    }
  }
  host->mark_stacking_dirty();
  // Node widgets no longer in this parent's scene children are stale here (walked over a
  // snapshot: `setParent(nullptr)` removes them from the live list).
  const QObjectList children = container->children();
  for (QObject* child : children) {
    auto* w = qobject_cast<QWidget*>(child);
    if (w == nullptr || !w->property(kNodeIdProperty).isValid() || wanted.contains(w)) continue;
    if (QtNodeView* stale = host->find(static_cast<uint32_t>(w->property(kNodeIdProperty).toULongLong()))) {
      if (stale->shadow != nullptr) {
        stale->shadow->hide();
        stale->shadow->setParent(nullptr);
      }
    }
    w->hide();
    w->setParent(nullptr);
  }
  host->restack_.insert(container);
  host->mark_scroll_extent(container);
}

// --- Per-kind bindings -------------------------------------------------------------------------

void NvQtWidget::Impl::mark_scroll_extent(QWidget* container) {
  if (container == nullptr) return;
  if (const QVariant owner = container->property(kScrollOwnerProperty); owner.isValid())
    scroll_dirty_.insert(reinterpret_cast<QtNodeView*>(owner.value<quintptr>()));
}

void NvQtWidget::Impl::place(QtNodeView& v, const host::NodeGeometry& node) {
  mark_scroll_extent(v.widget->parentWidget());  // a child's box moves its parent's extent
  if (v.scroll != nullptr) scroll_dirty_.insert(&v);  // the viewport may have resized
  const bool rect_changed = v.local.x != node.local.x || v.local.y != node.local.y ||
                            v.local.width != node.local.width || v.local.height != node.local.height;
  v.scene_parent_id = node.parent;
  v.local = node.local;
  v.transform = node.transform;
  if (rect_changed && !promoted_nodes_.empty()) any_stacking_dirty_in_sync_ = true;
  sync_stacking_rank(v, node.index);
  sync_ordered_container(node.index, v.ordered_container, v.ordered_container_known);
  refresh_sticky(v, node.index);
  if (!v.top_layer) {
    place_node_widget(v);
    if (v.scroll != nullptr) {
      host::ScopedBoolFlag guard(v.scrolling_programmatically);
      v.scroll->setGeometry(0, 0, v.widget->width(), v.widget->height());
    }
  }
}

void NvQtWidget::Impl::apply_box(QtNodeView& v, const host::NodeGeometry& node) {
  if (v.frame != nullptr) {
    v.frame->set_visual(v.visual, QRectF(node.content.x, node.content.y, node.content.width, node.content.height), v.clips);
  }
  if (v.shadow != nullptr) {
    const NvLayoutRect& box = v.top_layer ? v.top_layer_box
                                          : (v.stacking_host_id != 0u ? v.promoted_local : node.local);
    const float sx = v.top_layer ? 0.0f : scroll_parent_rtl_shift(v.widget->parentWidget()) + v.sticky_dx;
    const float sy = v.top_layer ? 0.0f : v.sticky_dy;
    v.shadow->set_shadow(v.visual, QRectF(box.x + sx, box.y + sy, box.width, box.height), v.frame, node_text_outset(v));
  }
}

void NvQtWidget::Impl::update_geometry(QtNodeView& v, const host::NodeData& node) {
  place(v, node);
  apply_visibility(v, node.display_none, node.visibility_hidden);
  v.opacity = node.visual.opacity;  // sealed to [0, 1] by `read_node`
  sync_layer_effect(v);  // the transform's origin follows the box
}

void NvQtWidget::Impl::update_visual(QtNodeView& v, const host::NodeData& node) {
  (void)resolve_visual(v.visual, node, v.applied);
  v.filter = v.visual.filter;
  v.clips = node.visual.overflow_x != NV_OVERFLOW_VISIBLE || node.visual.overflow_y != NV_OVERFLOW_VISIBLE;
  const bool rtl_changed = v.is_rtl != node.is_rtl;
  v.is_rtl = node.is_rtl;
  if (rtl_changed && v.scroll != nullptr && v.fading_edge_length > 0.0f) v.scroll->viewport()->update();
  QWidget* parent = v.widget->parentWidget();
  const bool want_outer = v.visual.has_outer_decoration() || node_text_outset(v) > 0.0;
  if (!want_outer) { delete v.shadow; v.shadow = nullptr; }
  else if (v.shadow == nullptr) { v.shadow = new NvQtShadowWidget(parent); if (parent != nullptr) restack_.insert(parent); }
  apply_box(v, node);
  if (v.shadow != nullptr) { v.shadow->setVisible(parent != nullptr && v.visible); v.shadow->setWindowOpacity(1.0); }
  sync_layer_effect(v);
}

// Modifier `PaintComponent`s draw on `NvQtNodeWidget` frames (`NativeKind::Node` / `Scroll`);
// `NativeComponent` leaf widgets have `v.frame == nullptr` — wrap them in a container view when
// attaching a modifier painter.
void NvQtWidget::Impl::sync_foreground_overlay(QtNodeView& v) {
  const bool want_fg =
      v.frame != nullptr && (v.frame->paint().active_paint & paint_components().paint_foreground_mask()).any();
  if (want_fg && v.foreground == nullptr) {
    v.foreground = new NvQtForegroundWidget(&v, v.frame);
    v.foreground->setGeometry(v.frame->rect());
    v.foreground->setVisible(true);
    v.foreground->raise();
    v.stacking_barrier_bits |= 64u; any_stacking_dirty_in_sync_ = true;
  } else if (!want_fg && v.foreground != nullptr) {
    v.foreground->detach();
    delete v.foreground;
    v.foreground = nullptr;
    v.stacking_barrier_bits &= ~64u; any_stacking_dirty_in_sync_ = true;
  }
}

void NvQtWidget::Impl::update_content(QtNodeView& v, const host::NodeData& node) {
  if (!resolve_content(v.frame->edit_paint(), v.applied, node)) { sync_foreground_overlay(v); return; }
  sync_foreground_overlay(v);
  QWidget* parent = v.widget->parentWidget();
  if (!v.visual.has_outer_decoration() && node_text_outset(v) <= 0.0) { delete v.shadow; v.shadow = nullptr; }
  else if (v.shadow == nullptr) { v.shadow = new NvQtShadowWidget(parent); if (parent != nullptr) restack_.insert(parent); }
  if (v.shadow != nullptr) { apply_box(v, node); v.shadow->setVisible(parent != nullptr && v.visible); v.shadow->update(); }
  v.frame->update(); if (v.foreground != nullptr) v.foreground->update();
}

void NvQtWidget::Impl::update_scroll(QtNodeView& v, const host::NodeData& node) {
  v.axes = (node.has_scroll || node.kind == host::NodeKind::Scroll) ? node.scroll.axes
           : (host::is_scrollable_overflow(node.visual.overflow_x) &&
              host::is_scrollable_overflow(node.visual.overflow_y))
               ? NV_SCROLL_AXES_BOTH
           : host::is_scrollable_overflow(node.visual.overflow_x) ? NV_SCROLL_AXES_HORIZONTAL
                                                                  : NV_SCROLL_AXES_VERTICAL;
  const Qt::ScrollBarPolicy shown = node.scroll.scrollbars == NV_SCROLLBARS_ALWAYS  ? Qt::ScrollBarAlwaysOn
                                    : node.scroll.scrollbars == NV_SCROLLBARS_NEVER ? Qt::ScrollBarAlwaysOff
                                                                                     : Qt::ScrollBarAsNeeded;
  const bool h = v.axes == NV_SCROLL_AXES_HORIZONTAL || v.axes == NV_SCROLL_AXES_BOTH;
  const bool vert = v.axes == NV_SCROLL_AXES_VERTICAL || v.axes == NV_SCROLL_AXES_BOTH;
  {
    host::ScopedBoolFlag guard(v.scrolling_programmatically);
    v.scroll->setHorizontalScrollBarPolicy(h ? shown : Qt::ScrollBarAlwaysOff);
    v.scroll->setVerticalScrollBarPolicy(vert ? shown : Qt::ScrollBarAlwaysOff);
  }
  v.overscroll_behavior_x = node.scroll.overscroll_behavior_x;
  v.overscroll_behavior_y = node.scroll.overscroll_behavior_y;
  v.scroll_paging = node.scroll.paging;
  v.scroll_snap_axis = node.scroll.scroll_snap_axis;
  v.wants_scroll_snap = node.wants(NV_SCROLL_EVENT_SNAP);
  v.wants_scroll_prepare = node.wants(NV_SCROLL_EVENT_PREPARE);
  if (!v.has_scroll_snap() && v.scroll_settle_timer != nullptr) v.scroll_settle_timer->stop();
  if (v.fading_edge_length != node.scroll.fading_edge_length) {
    v.fading_edge_length = node.scroll.fading_edge_length;
    QWidget* vp = v.scroll->viewport();
    if (v.fading_edge_length > 0.0f) {
      if (dynamic_cast<NvQtFadingEdgeEffect*>(vp->graphicsEffect()) == nullptr) {
        vp->setGraphicsEffect(new NvQtFadingEdgeEffect(&v, vp));
      }
    } else if (dynamic_cast<NvQtFadingEdgeEffect*>(vp->graphicsEffect()) != nullptr) {
      vp->setGraphicsEffect(nullptr);
    }
    vp->update();
  }
  scroll_dirty_.insert(&v);
  // Canonical sequence-gated programmatic scroll (`requested_scroll_seq`).
  if (node.scroll.requested_seq == 0u) {
    v.last_requested_seq = 0u;
  } else if (node.scroll.requested_seq != v.last_requested_seq) {
    v.last_requested_seq = node.scroll.requested_seq;
    v.requested_x = node.scroll.requested_x;
    v.requested_y = node.scroll.requested_y;
    v.request_pending = true;
    erase_pending_scroll(v.id);
    if (v.scroll_settle_timer != nullptr) v.scroll_settle_timer->stop();
  }
}

void NvQtWidget::Impl::update_interaction(QtNodeView& v, const host::NodeData& node) {
  v.interaction_events = node.interaction.events;
  v.drag_events = node.drag_drop.events;
  v.drag_accept = node.drag_drop.accept;
  v.drop_effect = node.drag_drop.drop_effect;
  v.wants_press = node.wants(NV_INTERACTION_EVENT_PRESS);
  v.pointer_events_none = node.pointer_events_none;
  v.keep_focus_on_press = node.interaction.keep_focus_on_press;
  v.widget->setAttribute(Qt::WA_TransparentForMouseEvents, (v.pointer_events_none || !v.visible) && node.children.empty());
  const bool activatable = v.visible && !node.interaction.disabled && !v.pointer_events_none && v.wants_press;
  if (v.visible && !v.pointer_events_none && node.interaction.cursor != NV_CURSOR_KIND_AUTO) {
    v.widget->setCursor(qt_cursor_shape(node.interaction.cursor));
  } else if (activatable) {
    v.widget->setCursor(Qt::PointingHandCursor);
  } else {
    v.widget->unsetCursor();
  }
  if (v.frame != nullptr) {
    const bool can_focus = v.visible && !node.interaction.disabled && (node.interaction.focusable ||
        (active_scene() != nullptr && active_scene()->reader().facts().focusable_at(node.index) != 0u));
    // A keep-focus node takes Tab focus but never click focus: pressing it leaves an editor focused.
    v.frame->setFocusPolicy(!can_focus ? Qt::NoFocus : (v.keep_focus_on_press ? Qt::TabFocus : Qt::StrongFocus));
    if (!can_focus && v.frame->hasFocus()) v.frame->clearFocus();
    v.frame->setMouseTracking(!v.pointer_events_none && node.wants(NV_INTERACTION_EVENT_POINTER_MOVE));
    const bool wants_drop = v.visible && !node.interaction.disabled && !v.pointer_events_none && v.drag_accept != 0u;
    v.frame->setAcceptDrops(wants_drop);
    if (!wants_drop) v.drag_session_id = 0u;
  }
}

void NvQtWidget::Impl::apply_semantics(QtNodeView& v, const host::NodeData& node) {
  std::optional<host::AriaRelations> rels;
  if (node.a11y.relations != 0u) rels = host::decode_aria_relations(scene_resource(node.a11y.relations, host::kAriaRelationsKind));
  NodeSemantics sem = node_semantics(node, rels);
  if (active_scene() != nullptr) fill_computed_accessible_name(sem, active_scene()->reader(), scene_tables(), node, rels);
  if (active_scene() != nullptr && active_scene()->reader().facts().focusable_at(node.index) != 0u) sem.focusable = true;
  const bool was_synced = v.synced;
  if (was_synced && sem == v.sem) return;
  const NodeSemantics before = std::move(v.sem);
  v.sem = std::move(sem);
  if (was_synced) notify_semantics_change(v.widget, before, v.sem);
  v.widget->setEnabled(v.stacking_host_id != 0u ? !is_subtree_disabled(&v) : !v.sem.disabled);
  if (before.disabled != v.sem.disabled && !promoted_nodes_.empty()) sync_promoted_disabled_states();
  if (v.frame == nullptr) {  // native components keep Qt's own accessible interface
    v.widget->setAccessibleName(v.sem.label);
    v.widget->setAccessibleDescription(v.sem.hint);
  }
}

void NvQtWidget::Impl::update_scroll_extents(QtNodeView& v) {
  const QSize vp = v.scroll->maximumViewportSize();
  float min_x = 0.0f, w = 0.0f, h = 0.0f;
  for (QObject* child : v.content->children()) {
    auto* cw = qobject_cast<QWidget*>(child);
    if (cw == nullptr || !cw->property(kNodeIdProperty).isValid()) continue;
    if (const QtNodeView* c = find(static_cast<uint32_t>(cw->property(kNodeIdProperty).toULongLong()))) {
      const NvLayoutRect& loc = c->stacking_host_id != 0u ? c->promoted_local : c->local;
      if (v.is_rtl) min_x = std::min(min_x, loc.x);
      w = std::max(w, loc.x + loc.width);
      h = std::max(h, loc.y + loc.height);
    }
  }
  const float shift = v.is_rtl ? std::max(0.0f, -min_x) : 0.0f;
  const bool horiz = v.axes == NV_SCROLL_AXES_HORIZONTAL || v.axes == NV_SCROLL_AXES_BOTH;
  const bool vert = v.axes == NV_SCROLL_AXES_VERTICAL || v.axes == NV_SCROLL_AXES_BOTH;
  const int cw = horiz ? std::max(vp.width(), static_cast<int>(std::ceil(std::max(w, static_cast<float>(vp.width())) + shift))) : vp.width();
  const int ch = vert ? std::max(vp.height(), static_cast<int>(std::ceil(h))) : vp.height();
  { host::ScopedBoolFlag guard(v.scrolling_programmatically); v.content->resize(cw, ch); }
  if (std::abs(v.rtl_origin_shift - shift) > 0.5f) {
    v.rtl_origin_shift = shift;
    for (QObject* child : v.content->children()) {
      auto* cw_w = qobject_cast<QWidget*>(child);
      if (cw_w != nullptr && cw_w->property(kNodeIdProperty).isValid())
        if (QtNodeView* c = find(static_cast<uint32_t>(cw_w->property(kNodeIdProperty).toULongLong()))) place_node_widget(*c);
    }
  }
}

}  // namespace nv::qt
