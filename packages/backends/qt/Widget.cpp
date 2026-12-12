#include <nv/qt/widget_internal.hpp>

#include <QEvent>
#include <QKeyEvent>
#include <QPainter>
#include <QResizeEvent>
#include <QScreen>
#include <QScrollArea>
#include <QScrollBar>
#include <QTimer>
#include <QWindow>
#include <QtGlobal>

#include <algorithm>
#include <cmath>

namespace nv::qt {

// --- Impl --------------------------------------------------------------------------------------

NvQtWidget::Impl::Impl(NvQtWidget* owner, QtHostConfig config) : QtHost(owner, config), owner_(owner) {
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
  restack_.clear();
  scroll_dirty_.clear();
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
  const size_t touched = sync_tree(scene.reader(), tree_, adapter_);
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
  return touched;
}

void NvQtWidget::Impl::after_sync() {
  settle_overlay_focus();
  for (QWidget* container : restack_) restack(container);
  restack_.clear();
  const std::vector<QtNodeView*> dirty(scroll_dirty_.begin(), scroll_dirty_.end());
  scroll_dirty_.clear();
  for (QtNodeView* v : dirty) update_scroll_extents(*v);
  const auto apply = [](QScrollBar* bar, float target) {
    if (!std::isnan(target)) {
      bar->setValue(static_cast<int>(std::lround(std::clamp(target, 0.0f, float(bar->maximum())))));
    }
  };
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
      apply(h, v->requested_x);
      apply(vert, v->requested_y);
    }
    moved.emplace_back(v->id, QPointF(h->value(), vert->value()));
  }
  // Sync runtime `scroll_offsets` (e.g. Layer-1 scroll anchoring) back to native scrollbars.
  for (const NvScrollOffset& off : published_scroll_offsets_) {
    if (has_pending_scroll(off.node_id)) continue;
    QtNodeView* v = find(off.node_id);
    if (v == nullptr || v->scroll == nullptr) continue;
    QScrollBar* h = v->scroll->horizontalScrollBar();
    QScrollBar* vert = v->scroll->verticalScrollBar();
    const bool diff_x = std::abs(static_cast<float>(h->value()) - off.x) > 0.5f;
    const bool diff_y = std::abs(static_cast<float>(vert->value()) - off.y) > 0.5f;
    if (!diff_x && !diff_y) continue;
    if (v->scroll_settle_timer != nullptr) v->scroll_settle_timer->stop();
    host::ScopedBoolFlag guard(v->scrolling_programmatically);
    if (diff_x) apply(h, off.x);
    if (diff_y) apply(vert, off.y);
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

#if QT_VERSION < QT_VERSION_CHECK(6, 6, 0)
// Qt < 6.6 has no `DevicePixelRatioChange`: follow the top-level `QWindow`'s `screenChanged`.
// `QPointer` nulls itself and Qt drops the connection when that window is destroyed.
void NvQtWidget::bindTopLevelWindowScreen() {
  QWidget* top = window();
  QWindow* win = top != nullptr ? top->windowHandle() : nullptr;
  if (win == bound_window_.data()) return;
  disconnect(screen_conn_);
  bound_window_ = win;
  screen_conn_ = win != nullptr
                     ? connect(win, &QWindow::screenChanged, this, [this](QScreen*) { syncDevicePixelRatio(); })
                     : QMetaObject::Connection{};
}
#endif

bool NvQtWidget::event(QEvent* event) {
  if (event == nullptr) return false;
  if (const QEvent::Type ty = event->type();
      ty == QEvent::TouchBegin || ty == QEvent::TouchUpdate || ty == QEvent::TouchEnd || ty == QEvent::TouchCancel) {
    event->accept(); return true;
  }
  const bool handled = QWidget::event(event);
  switch (event->type()) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 6, 0)
    case QEvent::DevicePixelRatioChange:
#else
    case QEvent::ScreenChangeInternal:
    case QEvent::WinIdChange:
#endif
    // Moving this widget OR an ancestor to another top-level window always hides it
    // (`setParent` hides) and re-showing delivers `Show` to every visible descendant, so `Show`
    // covers ancestor moves that never send this widget a `ParentChange`.
    case QEvent::Show:
    case QEvent::ParentChange:
#if QT_VERSION < QT_VERSION_CHECK(6, 6, 0)
      bindTopLevelWindowScreen();
#endif
      syncDevicePixelRatio();  // idempotent: `set_surface_size` ignores unchanged size/scale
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
  v->content = native->child_container(v->widget);
  if (v->content == nullptr) v->content = v->widget;
  v->widget->setProperty(kNodeIdProperty, QVariant::fromValue<qulonglong>(id));
  return v;
}

QWidget* NvQtWidget::Impl::Adapter::detach_unmounted(uint32_t, Handle& view) {
  QtNodeView* v = view;
  if (v == nullptr) return nullptr;
  host->forget_overlay(v);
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

}  // namespace nv::qt
