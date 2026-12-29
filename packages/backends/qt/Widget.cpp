#include <nv/qt/widget_internal.hpp>
#include <nv/host/stacking.hpp>

#include <QEvent>
#include <QKeyEvent>
#include <QOperatingSystemVersion>
#include <QPainter>
#include <QResizeEvent>
#include <QScreen>
#include <QScrollArea>
#include <QScrollBar>
#include <QTimer>
#include <QWindow>
#include <QtGlobal>

#if defined(Q_OS_WIN)
#include <nv/host/win32_display_corners.hpp>
#endif

#include <algorithm>
#include <cmath>

namespace nv::qt {

bool QtHost::sync_window_display_corners(const QWindow* win, const QRectF& surface_in_win) noexcept {
  if (win == nullptr || (win->windowStates() & (Qt::WindowMaximized | Qt::WindowFullScreen)) != 0) {
    return set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u});
  }
#if defined(Q_OS_WIN)
  if (win->handle() != nullptr && win->winId() != 0) {
    return set_display_corners(host::query_win32_window_display_corners(
        reinterpret_cast<HWND>(win->winId()),
        static_cast<float>(win->devicePixelRatio()),
        static_cast<float>(surface_in_win.x()),
        static_cast<float>(surface_in_win.y()),
        static_cast<float>(surface_in_win.width()),
        static_cast<float>(surface_in_win.height())));
  }
  return set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, 0.0f, 0.0f, 0u});
#else
  NvDisplayCornerRadii win_corners{0.0f, 0.0f, 0.0f, 0.0f, 0u};
#if defined(Q_OS_MACOS)
  const bool frameless = (win->flags() & Qt::FramelessWindowHint) != 0;
  win_corners = host::infer_macos_window_display_corners(
      false, frameless, !frameless, 0.0f, QOperatingSystemVersion::current().majorVersion());
#endif
  const QSize sz = win->size();
  const QMargins fm = win->frameMargins();
#if defined(Q_OS_MACOS)
  // macOS windows have only a top titlebar (no left/right/bottom chrome); ignore synthetic
  // side/bottom margins reported by offscreen QPA (`QMargins(2, 2, 2, 2)`).
  const float win_w = static_cast<float>(sz.width());
  const float win_h = static_cast<float>(sz.height() + fm.top());
  const float sx = static_cast<float>(surface_in_win.x());
  const float sy = static_cast<float>(surface_in_win.y() + fm.top());
#else
  const float win_w = static_cast<float>(sz.width() + fm.left() + fm.right());
  const float win_h = static_cast<float>(sz.height() + fm.top() + fm.bottom());
  const float sx = static_cast<float>(surface_in_win.x() + fm.left());
  const float sy = static_cast<float>(surface_in_win.y() + fm.top());
#endif
  return set_display_corners(host::mask_display_corners_for_surface(
      win_corners, win_w, win_h, sx, sy,
      static_cast<float>(surface_in_win.width()), static_cast<float>(surface_in_win.height())));
#endif
}

// --- Impl --------------------------------------------------------------------------------------

NvQtWidget::Impl::Impl(NvQtWidget* owner, QtHostConfig config) : QtHost(owner, config), owner_(owner) {
  set_on_surface_recreated([owner] { owner->syncDisplayCorners(); });
  install_accessible_factory();
  owner_->setAttribute(Qt::WA_Hover, true);
  owner_->setAttribute(Qt::WA_AcceptTouchEvents, true);
  content_root_ = new QWidget(owner_);
  content_root_->setAttribute(Qt::WA_NoSystemBackground, true);
  content_root_->setAutoFillBackground(false);
  content_root_->setGeometry(0, 0, static_cast<int>(std::lround(config.width)),
                             static_cast<int>(std::lround(config.height)));
  content_root_->show();
  install_top_layer();
}

NvQtWidget::Impl::~Impl() {
  tearing_down_ = true;
  teardown_top_layer();
  shutdown();
}

QScreen* NvQtWidget::Impl::host_screen() const noexcept { return owner_ != nullptr ? owner_->screen() : nullptr; }

QtNodeView* NvQtWidget::Impl::find(uint32_t id) noexcept {
  QtNodeView** v = tree_.find(id);
  return v != nullptr ? *v : nullptr;
}

QtNodeView* NvQtWidget::Impl::find_by_dom_id(std::string_view dom_id) noexcept {
  if (dom_id.empty()) return nullptr;
  QtNodeView* found = nullptr;
  tree_.for_each_view([&](QtNodeView*& v) {
    if (found == nullptr && v != nullptr && v->dom_id == dom_id) found = v;
  });
  return found;
}

QList<QPair<QAccessibleInterface*, QAccessible::Relation>> NvQtWidget::Impl::accessible_relations_for(
    const QtNodeView& view, QAccessible::Relation match) const {
  QList<QPair<QAccessibleInterface*, QAccessible::Relation>> out;
  auto* self = const_cast<Impl*>(this);
  const auto add_targets = [&](std::string_view idrefs, QAccessible::RelationFlag rel) {
    if ((match & rel) == 0 || idrefs.empty()) return;
    for (const std::string_view token : host::split_ascii_ws(idrefs)) {
      if (QtNodeView* target = self->find_by_dom_id(token); target != nullptr && target->widget != nullptr) {
        if (QAccessibleInterface* iface = QAccessible::queryAccessibleInterface(target->widget)) {
          out.emplace_back(iface, rel);
        }
      }
    }
  };
  add_targets(view.sem.labelled_by, QAccessible::Labelled);
  add_targets(view.sem.described_by, QAccessible::Described);
  add_targets(view.sem.controls, QAccessible::Controller);
  return out;
}

QAccessibleInterface* NvQtWidget::Impl::active_descendant_for(const QtNodeView& view) const {
  if (view.sem.active_descendant.empty()) return nullptr;
  auto* self = const_cast<Impl*>(this);
  for (const std::string_view token : host::split_ascii_ws(view.sem.active_descendant)) {
    if (QtNodeView* target = self->find_by_dom_id(token); target != nullptr && target->widget != nullptr) {
      return QAccessible::queryAccessibleInterface(target->widget);
    }
  }
  return nullptr;
}

void NvQtWidget::Impl::clear_views() {
  tree_.clear(adapter_);  // hands `set_top_layers` an empty list: scrims and inertness drop
  native_components_.clear_plugins();
  native_components_.reset_binding();
  modal_focus_.clear();
  virtual_focused_node_ = 0u;
  yielded_native_pointers_.clear();
  transformed_nodes_.clear();
  transformed_mouse_grab_.clear();
  transformed_hover_widget_.clear();
  promoted_nodes_.clear();
  promoted_by_host_.clear();
  stacking_candidates_.clear();
  comp_anim_sc_nodes_.clear();
  any_stacking_dirty_in_sync_ = false;
  root_ordered_container_ = false;
  root_ordered_known_ = false;
  restack_.clear();
  scroll_dirty_.clear();
  saved_keyboard_scrolls_.clear();
  clear_pending_scrolls();
  root_synced_ = false;
  root_sem_ = {};
  if (content_root_ != nullptr) content_root_->setEnabled(true);
}

void NvQtWidget::Impl::invalidate_node_paint(uint32_t node_id) noexcept {
  QtNodeView* v = find(node_id);
  if (v == nullptr) return;
  ++v->redraw_count;
  if (v->frame != nullptr) v->frame->update();
  if (v->foreground != nullptr) v->foreground->update();
}

void NvQtWidget::Impl::on_frame0_booted() {
  clear_pending_scrolls();
  saved_keyboard_scrolls_.clear();
  virtual_focused_node_ = 0u;
  if (QWidget* fw = owner_->focusWidget(); fw != nullptr && owner_->isAncestorOf(fw)) {
    fw->clearFocus();
  }
  root_synced_ = false;
  root_sem_ = {};
  if (content_root_ != nullptr) content_root_->setEnabled(true);
}

size_t NvQtWidget::Impl::sync_views(const host::RuntimeSceneGuard& scene) {
  const uint32_t focused_before = focused_node();  // before hiding a closed overlay moves Qt focus
  const bool has_stacking = !promoted_nodes_.empty() || !stacking_candidates_.empty();
  any_stacking_dirty_in_sync_ =
      has_stacking && (!scene.reader().moved_indices().empty() || !scene.reader().removed_ids().empty());
  const size_t touched = sync_tree(scene.reader(), tree_, adapter_);
  reconcile_stacking_promotions(scene.reader());
  if (!restack_.empty()) {
    for (QWidget* container : restack_) restack_with_scene(container, &scene.reader());
    restack_.clear();
  }
  if (virtual_focused_node_ != 0u) {
    const auto& r = scene.reader();
    const uint32_t idx = host::node_index(virtual_focused_node_);
    const NvNodeRow* row = r.is_live(idx) ? r.row(idx) : nullptr;
    if (row == nullptr || row->generation != host::node_generation(virtual_focused_node_) || r.facts().focusable_at(idx) == 0u) {
      clear_virtual_focus();
    }
  }
  modal_focus_.update(tree_.top_layer(), focused_before);
  const auto offs = scene.reader().scroll_offsets();
  published_scroll_offsets_.assign(offs.begin(), offs.end());
  if (!sticky_index_.empty()) {
    sticky_index_.refresh_all(
        scene.reader(),
        [&](uint32_t sc_id) -> std::pair<float, float> {
          if (QtNodeView* sc = find(sc_id); sc != nullptr && sc->scroll != nullptr) {
            QScrollBar* h = sc->scroll->horizontalScrollBar();
            return {host::native_scroll_x_to_core(static_cast<float>(h->value()), static_cast<float>(h->maximum()), sc->is_rtl),
                    static_cast<float>(sc->scroll->verticalScrollBar()->value())};
          }
          const NvScrollOffset off = scene.reader().scroll_offset(sc_id);
          return {off.x, off.y};
        },
        [&](uint32_t nid, const host::StickyConstraint& c, float dx, float dy) {
          if (QtNodeView* n = find(nid); n != nullptr && !n->top_layer && n->widget != nullptr) {
            n->sticky = c; n->sticky_dx = dx; n->sticky_dy = dy;
            place_node_widget(*n);
          }
        });
  }
  return touched;
}

void NvQtWidget::Impl::after_sync() {
  if (!settle_overlay_focus()) return;
  for (QWidget* container : restack_) restack(container);
  restack_.clear();
  const std::vector<QtNodeView*> dirty(scroll_dirty_.begin(), scroll_dirty_.end());
  scroll_dirty_.clear();
  std::vector<std::pair<QtNodeView*, float>> rtl_reconcile;
  for (QtNodeView* v : dirty) {
    if (v->is_rtl && v->scroll != nullptr) {
      QScrollBar* h = v->scroll->horizontalScrollBar();
      rtl_reconcile.emplace_back(v, host::native_scroll_x_to_core(static_cast<float>(h->value()), static_cast<float>(h->maximum()), true));
    }
    update_scroll_extents(*v);
  }
  const auto apply = [](QScrollBar* bar, float target, bool rtl_x) {
    if (!std::isnan(target)) {
      const float max_v = static_cast<float>(bar->maximum());
      const float clamped = rtl_x ? host::core_scroll_x_to_native(target, max_v, true)
                                  : std::clamp(target, 0.0f, max_v);
      bar->setValue(static_cast<int>(std::lround(clamped)));
    }
  };
  for (const auto& [v, logical_x] : rtl_reconcile) {
    if (v->request_pending || has_pending_scroll(v->id)) continue;
    QScrollBar* h = v->scroll->horizontalScrollBar();
    const float want = host::core_scroll_x_to_native(logical_x, static_cast<float>(h->maximum()), true);
    if (std::abs(static_cast<float>(h->value()) - want) > 0.5f) {
      host::ScopedBoolFlag guard(v->scrolling_programmatically);
      apply(h, logical_x, true);
    }
  }
  std::vector<std::pair<uint32_t, QPointF>> moved;
  for (QtNodeView* v : dirty) {
    if (!v->request_pending) continue;
    v->request_pending = false;
    erase_pending_scroll(v->id);
    if (v->scroll_settle_timer != nullptr) v->scroll_settle_timer->stop();
    QScrollBar* h = v->scroll->horizontalScrollBar();
    QScrollBar* vert = v->scroll->verticalScrollBar();
    {
      host::ScopedBoolFlag guard(v->scrolling_programmatically);
      apply(h, v->requested_x, v->is_rtl);
      apply(vert, v->requested_y, false);
    }
    const float core_x = host::native_scroll_x_to_core(static_cast<float>(h->value()), static_cast<float>(h->maximum()), v->is_rtl);
    moved.emplace_back(v->id, QPointF(core_x, vert->value()));
  }
  // Sync runtime `scroll_offsets` (e.g. Layer-1 scroll anchoring) back to native scrollbars.
  for (const NvScrollOffset& off : published_scroll_offsets_) {
    if (has_pending_scroll(off.node_id)) continue;
    QtNodeView* v = find(off.node_id);
    if (v == nullptr || v->scroll == nullptr) continue;
    QScrollBar* h = v->scroll->horizontalScrollBar();
    QScrollBar* vert = v->scroll->verticalScrollBar();
    const float want_x = host::core_scroll_x_to_native(off.x, static_cast<float>(h->maximum()), v->is_rtl);
    const bool diff_x = std::abs(static_cast<float>(h->value()) - want_x) > 0.5f;
    const bool diff_y = std::abs(static_cast<float>(vert->value()) - off.y) > 0.5f;
    if (!diff_x && !diff_y) continue;
    if (v->scroll_settle_timer != nullptr) v->scroll_settle_timer->stop();
    host::ScopedBoolFlag guard(v->scrolling_programmatically);
    if (diff_x) apply(h, off.x, v->is_rtl);
    if (diff_y) apply(vert, off.y, false);
  }
  published_scroll_offsets_.clear();
  for (const auto& [id, offset] : moved) {
    (void)set_scroll_offset(id, static_cast<float>(offset.x()), static_cast<float>(offset.y()));
  }
}

// --- NvQtWidget -------------------------------------------------------------------------------

NvQtWidget::NvQtWidget(QtHostConfig config, QWidget* parent)
    : QWidget(parent), impl_(std::make_unique<Impl>(this, config)) {
  setAttribute(Qt::WA_OpaquePaintEvent, false);
  setFocusPolicy(Qt::NoFocus);
  resize(static_cast<int>(std::lround(impl_->config().width)), static_cast<int>(std::lround(impl_->config().height)));
}

NvQtWidget::~NvQtWidget() = default;

QtHost& NvQtWidget::host() noexcept { return *impl_; }
const QtHost& NvQtWidget::host() const noexcept { return *impl_; }

bool NvQtWidget::registerNativeViewComponent(std::unique_ptr<QtWidgetNativeViewComponent> component) {
  return register_qt_native_component(*impl_, std::move(component));
}

QWidget* NvQtWidget::nativeWidgetForNodeId(uint32_t nodeId) const {
  if (host::node_index(nodeId) == host::kRootIndex) return const_cast<NvQtWidget*>(this);
  const QtNodeView* v = impl_->find(nodeId);
  return v != nullptr ? v->widget : nullptr;
}

uint32_t NvQtWidget::nodeIdForNativeWidget(const QWidget* widget) const {
  if (widget == nullptr) return 0u;
  const QVariant id = widget->property(kNodeIdProperty);
  if (!id.isValid()) return 0u;
  const auto node = static_cast<uint32_t>(id.toULongLong());
  return impl_->find(node) != nullptr ? node : 0u;
}

uint32_t NvQtWidget::hitTestNode(QPointF surfacePos) const {
  const QtNodeView* v = impl_->pick(surfacePos);
  return v != nullptr ? v->id : 0u;
}

std::optional<NodeSemantics> NvQtWidget::accessibilityInfoForNodeId(uint32_t nodeId) const {
  if (host::node_index(nodeId) == host::kRootIndex) return impl_->root_sem_;
  const QtNodeView* v = impl_->find(nodeId);
  return v != nullptr ? std::optional<NodeSemantics>(v->sem) : std::nullopt;
}

bool NvQtWidget::isComposingNode(uint32_t nodeId) const noexcept {
  const QtNodeView* v = impl_->find(nodeId);
  return v != nullptr && v->kind == NativeKind::NativeComponent &&
         impl_->native_components_.is_composing(v->primary_slot, v->widget);
}

uint64_t NvQtWidget::componentRedrawCountForNodeId(uint32_t nodeId) const {
  const QtNodeView* v = impl_->find(nodeId);
  return v != nullptr ? v->redraw_count : 0u;
}

size_t NvQtWidget::viewCount() const { return impl_->tree_.size(); }

uint64_t NvQtWidget::reconcileUpdateCount() const noexcept { return impl_->reconcile_update_count_; }
uint64_t NvQtWidget::reconcileMoveCount() const noexcept { return impl_->reconcile_move_count_; }

QWidget* NvQtWidget::contentRootWidget() const noexcept { return impl_->content_root_; }
bool NvQtWidget::hasOpenModalOverlay() const noexcept { return impl_->tree_.top_layer().topmost_modal() != 0u; }
size_t NvQtWidget::topLayerCount() const noexcept { return impl_->tree_.top_layer().overlays().size(); }
bool NvQtWidget::isBackgroundInert() const noexcept {
  return impl_->content_root_->property(kInertProperty).toBool();
}
std::optional<QColor> NvQtWidget::scrimColorAt(size_t index) const { return impl_->scrim_color(index); }

const NodeSemantics& NvQtWidget::semantics() const noexcept { return impl_->root_sem_; }

QSize NvQtWidget::sizeHint() const {
  return QSize(static_cast<int>(std::lround(impl_->config().width)),
               static_cast<int>(std::lround(impl_->config().height)));
}

void NvQtWidget::syncDevicePixelRatio() {
  if (impl_ == nullptr) return;
  const QSize sz = size();
  if (sz.width() <= 0 || sz.height() <= 0) return;
  impl_->set_surface_size(static_cast<float>(sz.width()), static_cast<float>(sz.height()),
                          static_cast<float>(devicePixelRatioF()));
}

void NvQtWidget::syncDisplayCorners() {
  if (impl_ == nullptr) return;
  QWidget* top = window();
  QWindow* win = top != nullptr ? top->windowHandle() : nullptr;
  const QPoint tl = top != nullptr ? mapTo(top, QPoint(0, 0)) : QPoint(0, 0);
  (void)impl_->sync_window_display_corners(win, QRectF(tl, size()));
}

void NvQtWidget::bindTopLevelWindow() {
  QWidget* top = window();
  QWindow* win = top != nullptr ? top->windowHandle() : nullptr;
  if (win == bound_window_.data()) return;
  if (QWindow* prev = bound_window_.data(); prev != nullptr) {
    disconnect(prev, &QWindow::widthChanged, this, &NvQtWidget::syncDisplayCorners);
    disconnect(prev, &QWindow::heightChanged, this, &NvQtWidget::syncDisplayCorners);
  }
  disconnect(window_state_conn_);
#if QT_VERSION < QT_VERSION_CHECK(6, 6, 0)
  disconnect(screen_conn_);
#endif
  bound_window_ = win;
  if (win != nullptr) {
    window_state_conn_ = connect(win, &QWindow::windowStateChanged, this, &NvQtWidget::syncDisplayCorners);
    connect(win, &QWindow::widthChanged, this, &NvQtWidget::syncDisplayCorners);
    connect(win, &QWindow::heightChanged, this, &NvQtWidget::syncDisplayCorners);
  } else {
    window_state_conn_ = {};
  }
#if QT_VERSION < QT_VERSION_CHECK(6, 6, 0)
  screen_conn_ = win != nullptr
                     ? connect(win, &QWindow::screenChanged, this, [this](QScreen*) { syncDevicePixelRatio(); })
                     : QMetaObject::Connection{};
#endif
}

bool NvQtWidget::event(QEvent* event) {
  if (event == nullptr) return false;
  if (const QEvent::Type ty = event->type();
      ty == QEvent::TouchBegin || ty == QEvent::TouchUpdate || ty == QEvent::TouchEnd || ty == QEvent::TouchCancel) {
    event->accept(); return true;
  }
  const bool handled = QWidget::event(event);
  switch (event->type()) {
    case QEvent::Move:
      syncDisplayCorners();
      break;
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
    case QEvent::DevicePixelRatioChange:
#else
    case QEvent::ScreenChangeInternal:
#endif
    case QEvent::WinIdChange:
    // Moving this widget OR an ancestor to another top-level window always hides it
    // (`setParent` hides) and re-showing delivers `Show` to every visible descendant, so `Show`
    // covers ancestor moves that never send this widget a `ParentChange`.
    case QEvent::Show:
    case QEvent::ParentChange:
    case QEvent::WindowStateChange:
      bindTopLevelWindow();
      syncDevicePixelRatio();  // idempotent: `set_surface_size` ignores unchanged size/scale
      syncDisplayCorners();
      break;
    default:
      break;
  }
  return handled;
}

void NvQtWidget::resizeEvent(QResizeEvent* event) {
  QWidget::resizeEvent(event);
  impl_->resize_layers(event->size());
  if (event->size().width() > 0 && event->size().height() > 0) {
    impl_->set_surface_size(static_cast<float>(event->size().width()), static_cast<float>(event->size().height()),
                            static_cast<float>(devicePixelRatioF()));
  }
  syncDisplayCorners();
}

void NvQtWidget::paintEvent(QPaintEvent*) {
  if (impl_->root_background_.alpha() == 0) return;
  QPainter p(this);
  p.fillRect(rect(), impl_->root_background_);
}

void NvQtWidget::keyPressEvent(QKeyEvent* event) {
  // A close-request key reaches the app like any key (a focused node view already forwarded it
  // before it propagated here; with none focused, through the root); the runtime closes the
  // overlay when it is unconsumed. Consumed here iff an open overlay would close for it.
  const MappedQtKey mapped = map_qt_key(*event);
  if (impl_->virtual_focused_node_ != 0u && !mapped.key.empty()) {
    (void)impl_->dispatch_key(impl_->virtual_focused_node_, NV_INTERACTION_EVENT_KEY_DOWN, mapped.key, mapped.code,
                              mapped.flags, mapped.key_code);
    if (host::is_close_request_key(mapped.key) && impl_->tree_.top_layer().owns_close_request(mapped.key)) {
      event->accept();
      return;
    }
  }
  if (host::is_close_request_key(mapped.key)) {
    const bool owns = impl_->tree_.top_layer().owns_close_request(mapped.key);
    if (impl_->focused_node() == 0u) {
      (void)impl_->dispatch_key(host::kRootIndex, NV_INTERACTION_EVENT_KEY_DOWN, mapped.key, mapped.code,
                                mapped.flags, mapped.key_code);
    }
    if (owns) {
      event->accept();
      return;
    }
  }
  if (event->matches(QKeySequence::Paste)) {
    const uint32_t target = impl_->virtual_focused_node_ != 0u
        ? impl_->virtual_focused_node_
        : (impl_->focused_node() != 0u ? impl_->focused_node() : host::kRootIndex);
    if (dispatch_qt_widget_clipboard_paste(*impl_, target, mapped.flags)) {
      event->accept();
      return;
    }
  }
  if (impl_->handle_selection_key(*event)) {
    event->accept();
    return;
  }
  QWidget::keyPressEvent(event);
}

bool NvQtWidget::focusNextPrevChild(bool next) {
  return (impl_ != nullptr && impl_->trap_tab(next)) || QWidget::focusNextPrevChild(next);
}

uint16_t NvQtWidget::Impl::Adapter::subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                            uint32_t index) const noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row != nullptr) {
    if (auto* n = host->native_components_.native_for_slot(row->primary_slot)) return n->subtag(scene, tables, index);
  }
  const bool rp = row != nullptr && host->paint_components().has_realizing_paint(row->primary_slot);
  return static_cast<uint16_t>(core_native_kind(host::read_node(scene, tables, index, {}), rp));
}

QtNodeView* NvQtWidget::Impl::Adapter::adopt_mounted(uint32_t id, uint8_t primary_slot, QWidget* w,
                                                      QtWidgetNativeViewComponent* native) {
  auto* v = new QtNodeView();
  v->host = host; v->id = id; v->kind = NativeKind::NativeComponent; v->primary_slot = primary_slot;
  v->widget = w != nullptr ? w : new QWidget();
  QWidget* child_box = native->child_container(v->widget);
  v->native_has_child_container = child_box != nullptr;
  v->content = child_box != nullptr ? child_box : v->widget;
  v->widget->setProperty(kNodeIdProperty, QVariant::fromValue<qulonglong>(id));
  return v;
}

QWidget* NvQtWidget::Impl::Adapter::detach_unmounted(uint32_t, Handle& view) {
  QtNodeView* v = view;
  if (v == nullptr) return nullptr;
  host->sticky_index_.erase(v->id);
  host->forget_stacking_node(v->id, v);
  if (!host->promoted_nodes_.empty() || !host->stacking_candidates_.empty()) host->any_stacking_dirty_in_sync_ = true;
  host->forget_overlay(v);
  host->transformed_nodes_.erase(v->id);
  host->scroll_dirty_.erase(v);
  host->erase_pending_scroll(v->id);
  host->restack_.erase(v->content);
  v->content->setProperty(kScrollOwnerProperty, QVariant());
  const QObjectList children = v->content->children();
  for (QObject* child : children) {
    if (auto* w = qobject_cast<QWidget*>(child);
        w != nullptr && (w->property(kNodeIdProperty).isValid() || dynamic_cast<NvQtShadowWidget*>(w) != nullptr)) {
      w->hide();
      w->setParent(nullptr);
    }
  }
  if (v->foreground != nullptr) v->foreground->detach();
  if (v->frame != nullptr) v->frame->detach();
  if (v->scroll != nullptr) {
    v->scroll->horizontalScrollBar()->disconnect(v->scroll);
    v->scroll->verticalScrollBar()->disconnect(v->scroll);
  }
  delete v->shadow;
  QWidget* w = v->widget;
  w->hide();
  w->setParent(nullptr);
  delete v;
  view = nullptr;
  return w;
}

void NvQtWidget::Impl::Adapter::sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables,
                                                  QtNodeView*& v, uint32_t index) {
  if (v == nullptr) return;
  const host::TextStyle ts = host::resolve_inherited_text_style(scene, tables.typography, index);
  update(v, host::read_node(scene, tables, index, ts));
}

void NvQtWidget::Impl::refresh_sticky(QtNodeView& v, uint32_t index) {
  bool toggled = false;
  const host::SceneReader* sr = active_scene() != nullptr ? &active_scene()->reader() : nullptr;
  (void)host::refresh_node_sticky(sr, sticky_index_, v.id, index, v.sticky, v.sticky_dx, v.sticky_dy, toggled,
                                  [&](uint32_t sc_id) {
                                    if (QtNodeView* sc = find(sc_id); sc != nullptr && sc->scroll != nullptr) {
                                      QScrollBar* h = sc->scroll->horizontalScrollBar();
                                      return std::pair<float, float>{
                                          host::native_scroll_x_to_core(static_cast<float>(h->value()), static_cast<float>(h->maximum()), sc->is_rtl),
                                          static_cast<float>(sc->scroll->verticalScrollBar()->value())};
                                    }
                                    const NvScrollOffset off = sr != nullptr ? sr->scroll_offset(sc_id) : NvScrollOffset{};
                                    return std::pair<float, float>{off.x, off.y};
                                  });
  if (toggled && v.widget != nullptr && v.widget->parentWidget() != nullptr) {
    restack_.insert(v.widget->parentWidget());
  }
}

void NvQtWidget::Impl::update_sticky_for_scroller(uint32_t scroller_id, float sx, float sy) {
  if (sticky_index_.empty()) return;
  sticky_index_.update_scroller(scroller_id, sx, sy, [&](uint32_t nid, float dx, float dy) {
    if (QtNodeView* n = find(nid); n != nullptr && !n->top_layer && n->widget != nullptr) {
      n->sticky_dx = dx;
      n->sticky_dy = dy;
      place_node_widget(*n);
    }
  });
}

}  // namespace nv::qt
