// `NvQtQuickItem`: the `RetainedTree` adapter building GUI-thread node records, the item's QML
// API, and the scene-graph entry points (`updatePaintNode` -> SGBuilder.cpp).
#include <nv/qt/quick_internal.hpp>

#include <QQuickWindow>
#include <QTimer>
#include <QtQml/qqml.h>

#include <algorithm>

namespace nv::qt {

namespace {

QRectF qrect(const NvLayoutRect& r) { return QRectF(r.x, r.y, r.width, r.height); }

}  // namespace

// --- Impl --------------------------------------------------------------------------------------

NvQtQuickItem::Impl::Impl(NvQtQuickItem* owner, QtHostConfig config) : QtHost(owner, config), owner_(owner) {
  set_on_surface_recreated([owner] { owner->syncDisplayCorners(); });
  root_.id = host::kRootIndex;
  root_.paint.visual.background = Qt::transparent;
  scroll_settle_timer_ = new QTimer(owner_);
  scroll_settle_timer_->setSingleShot(true);
  scroll_settle_timer_->setInterval(60);
  QObject::connect(scroll_settle_timer_, &QTimer::timeout, owner_, [this]() {
    if (pending_snap_node_ != 0u) settle_scroll_snap(pending_snap_node_);
  });
}

NvQtQuickItem::Impl::~Impl() {
  tearing_down_ = true;
  cancel_scroll_snap();
  shutdown();
}

QScreen* NvQtQuickItem::Impl::host_screen() const noexcept {
  return (owner_ != nullptr && owner_->window() != nullptr) ? owner_->window()->screen() : nullptr;
}

QuickNodeView* NvQtQuickItem::Impl::find(uint32_t id) noexcept {
  if (host::node_index(id) == host::kRootIndex) return &root_;
  QuickNodeView** v = tree_.find(id);
  return v != nullptr ? *v : nullptr;
}

const QuickNodeView* NvQtQuickItem::Impl::find(uint32_t id) const noexcept {
  return const_cast<Impl*>(this)->find(id);
}

QuickNodeView* NvQtQuickItem::Impl::find_by_dom_id(std::string_view dom_id) noexcept {
  if (dom_id.empty()) return nullptr;
  if (root_.dom_id == dom_id) return &root_;
  QuickNodeView* found = nullptr;
  tree_.for_each_view([&](QuickNodeView*& v) {
    if (found == nullptr && v != nullptr && v->dom_id == dom_id) found = v;
  });
  return found;
}

namespace {

/// Queues `v` for the scene-graph builder once (O(1); `destroy` tombstones its slot).
void queue_sg(std::vector<QuickNodeView*>& queue, QuickNodeView& v) {
  if (v.sg_dirty_slot >= 0) return;
  v.sg_dirty_slot = static_cast<int32_t>(queue.size());
  queue.push_back(&v);
}

/// Removes `k` from its parent's child list: O(1) swap-remove at its `slot` (the moved sibling
/// takes the slot; paint order sorts by `order`, so the swap never reorders painting).
void unlink_from_parent(QuickNodeView& k) {
  std::vector<QuickNodeView*>& siblings = k.parent->children;
  if (k.slot < siblings.size() && siblings[k.slot] == &k) {
    QuickNodeView* moved = siblings.back();
    siblings[k.slot] = moved;
    moved->slot = k.slot;
    siblings.pop_back();
  } else if (const auto it = std::find(siblings.begin(), siblings.end(), &k); it != siblings.end()) {
    // Unreachable while `slot` is maintained; never leave a dangling sibling pointer behind.
    for (auto after = siblings.erase(it); after != siblings.end(); ++after) {
      (*after)->slot = static_cast<uint32_t>(after - siblings.begin());
    }
  }
  std::erase(k.parent->paint_order, &k);
  k.parent = nullptr;
}

}  // namespace

void NvQtQuickItem::Impl::mark_dirty(QuickNodeView& v) {
  queue_sg(sg_dirty_, v);
  scene_changed_ = true;
  if (!tearing_down_) schedule_frame();
}

void NvQtQuickItem::Impl::schedule_frame() {
  owner_->polish();  // rasterize on the GUI thread before the render thread syncs
  owner_->update();
}

void NvQtQuickItem::Impl::defer_upload(std::span<QuickNodeView* const> stale) {
  for (QuickNodeView* v : stale) queue_sg(sg_dirty_, *v);
  if (tearing_down_) return;
  // `polish()` / `update()` are GUI-thread calls: post them (dropped with the item).
  QMetaObject::invokeMethod(owner_, [impl = this] { impl->schedule_frame(); }, Qt::QueuedConnection);
}

void NvQtQuickItem::Impl::reset_scene_graph() {
  sg_dead_.clear();  // deleted with the tree they belonged to
  for (QuickNodeView* v : sg_dirty_) {
    if (v != nullptr) v->sg_dirty_slot = -1;
  }
  sg_dirty_.clear();
  const auto requeue = [this](QuickNodeView& v) {
    v.sg = nullptr;
    mark_children_dirty(v);
    queue_sg(sg_dirty_, v);
  };
  requeue(root_);
  top_layers_dirty_ = true;
  // Every record, also those detached right now (their wrappers belonged to the dropped tree).
  tree_.for_each_view([&](QuickNodeView*& v) {
    if (v != nullptr) requeue(*v);
  });
}

void NvQtQuickItem::Impl::bump_paint(QuickNodeView& v) {
  ++v.paint_generation;
  mark_dirty(v);
  bump_capturing_ancestors(v);
}

void NvQtQuickItem::Impl::bump_capturing_ancestors(QuickNodeView& v) {
  for (QuickNodeView* p = v.paint_host != nullptr ? v.paint_host : v.parent; p != nullptr;
       p = p->paint_host != nullptr ? p->paint_host : p->parent) {
    if (p->raster.captures_subtree || quick_captures_subtree(*p)) { ++p->paint_generation; mark_dirty(*p); }
  }
}

QPointF NvQtQuickItem::Impl::origin_of(const QuickNodeView& v) const {
  QPointF origin;
  for (const QuickNodeView* n = &v; n != nullptr && n != &root_; n = n->parent) {
    if (n->top_layer) {
      origin += n->top_layer_pos;
      break;
    }
    origin += n->local.topLeft();
    if (n->parent != nullptr) origin -= n->parent->scroll;
  }
  return origin;
}

void NvQtQuickItem::Impl::clear_views() {
  cancel_scroll_snap();
  clear_pending_scrolls();
  tree_.clear(adapter_);
  native_components_.clear_plugins();
  native_components_.reset_binding();
  root_.children.clear();
  clear_stacking_state();
  mark_children_dirty(root_);
  top_layers_.clear();
  top_layers_dirty_ = true;
  scrollers_.clear();
  saved_keyboard_scrolls_.clear();
  saved_flickable_scrolls_.clear();
  native_item_count_ = 0u;
  focused_ = 0u;
  yielded_native_pointers_.clear();
  modal_focus_.clear();
  focusable_facts_.clear();
  mark_dirty(root_);
}

void NvQtQuickItem::Impl::invalidate_node_paint(uint32_t node_id) noexcept {
  QuickNodeView* v = find(node_id);
  if (v == nullptr || v == &root_) return;
  ++v->component_redraws;
  bump_paint(*v);
}

size_t NvQtQuickItem::Impl::sync_views(const host::RuntimeSceneGuard& scene) {
  const uint32_t focused_before = focused_;  // destroy / set_top_layers may clear it
  begin_stacking_sync(scene.reader());
  const size_t touched = sync_tree(scene.reader(), tree_, adapter_) + tree_.moved();
  reconcile_stacking_promotions(scene.reader());
  modal_focus_.update(tree_.top_layer(), focused_before);
  if (const uint32_t n = scene.reader().node_capacity(); touched > 0u || focusable_facts_.size() != n) {
    focusable_facts_.resize(n);
    for (uint32_t i = 0u; i < n; ++i) focusable_facts_[i] = scene.reader().facts().focusable_at(i);
  }
  // Scroll offsets change without dirtying their node: read them every frame.
  for (QuickNodeView* v : scrollers_) {
    if (has_pending_scroll(v->id)) continue;
    const NvScrollOffset off = scene.reader().scroll_offset(v->id);
    const QPointF now(off.x, off.y);
    if (now != v->scroll) {
      v->scroll = now; update_sticky_for_scroller(v->id, static_cast<float>(now.x()), static_cast<float>(now.y()));
      sync_subtree_native_items(*v);
      if (v->fading_edge_length > 0.0f) bump_paint(*v); else mark_dirty(*v);
    }
  }
  refresh_all_sticky(scene.reader());
  if (scene.reader().frame_id() != frame_id_) { frame_id_ = scene.reader().frame_id(); scene_changed_ = scene_changed_ || touched > 0u; }
  return touched;
}

void NvQtQuickItem::Impl::after_sync() {
  if (!settle_overlay_focus()) return;
  std::vector<std::pair<uint32_t, QPointF>> requests;
  for (QuickNodeView* v : scrollers_) {
    if (!v->request_pending) continue;
    v->request_pending = false; erase_pending_scroll(v->id);
    requests.emplace_back(v->id, QPointF(std::isnan(v->requested_x) ? v->scroll.x() : v->requested_x,
                                         std::isnan(v->requested_y) ? v->scroll.y() : v->requested_y));
  }
  for (const auto& [id, target] : requests) {
    cancel_scroll_snap(id);
    if (const auto now = set_scroll_offset(id, static_cast<float>(target.x()), static_cast<float>(target.y()))) {
      if (QuickNodeView* v = find(id); v != nullptr && *now != v->scroll) {
        v->scroll = *now; update_sticky_for_scroller(id, static_cast<float>(now->x()), static_cast<float>(now->y())); sync_subtree_native_items(*v);
        if (v->fading_edge_length > 0.0f) bump_paint(*v); else mark_dirty(*v);
      }
    }
  }
  if (scene_changed_ && !tearing_down_) { scene_changed_ = false; Q_EMIT owner_->sceneChanged(); }
}

// --- Adapter -----------------------------------------------------------------------------------

QuickNodeView* NvQtQuickItem::Impl::Adapter::create(const host::NodeData& node) {
  auto* v = new QuickNodeView();
  v->id = node.id;
  return v;
}

void NvQtQuickItem::Impl::Adapter::update(QuickNodeView*& v, const host::NodeData& node) {
  host->update_record(*v, node);
}

void NvQtQuickItem::Impl::Adapter::move(QuickNodeView*& v, const host::NodeGeometry& node) {
  ++host->stats_.nodesMoved;
  host->move_record(*v, node);
  if (v->native_item != nullptr) {
    if (auto* native = host->native_components_.native_for_slot(v->primary_slot)) {
      QtQuickSyncContext ctx{host->owner_, host}; native->move(ctx, v->native_item, node);
    }
  }
}

void NvQtQuickItem::Impl::Adapter::update_root(const host::NodeData& node) {
  QuickNodeView& r = host->root_;
  const bool was_synced = r.synced;
  host->sync_stacking(r, node.index);
  const QColor bg = resolve_background_color(
      node.visual.background, host->scene_resource(node.visual.background_fill, host::kBackgroundFillKind));
  if (bg != r.paint.visual.background || !was_synced) {
    r.paint.visual.background = bg;
    r.synced = true;
    host->bump_paint(r);
  }
  r.interaction_events = node.interaction.events;
  r.disabled = node.interaction.disabled;
  r.dom_id.assign(node.debug_id.id);
  std::optional<host::AriaRelations> rels;
  if (node.a11y.relations != 0u) {
    rels = host::decode_aria_relations(host->scene_resource(node.a11y.relations, host::kAriaRelationsKind));
  }
  NodeSemantics sem = node_semantics(node, rels);
  if (host->active_scene() != nullptr) {
    fill_computed_accessible_name(sem, host->active_scene()->reader(), host->scene_tables(), node, rels);
  }
  if (!was_synced || !(sem == r.sem)) {
    const NodeSemantics before = std::move(r.sem);
    r.sem = std::move(sem);
    if (was_synced) host->a11y_semantics_changed(r, before);
  }
}

void NvQtQuickItem::Impl::Adapter::destroy(uint32_t id, QuickNodeView*& v) {
  if (v == nullptr) return;
  host->sticky_index_.erase(id);
  host->forget_stacking_node(id, v);
  host->pending_paint_order_.erase(v);
  if (!host->promoted_nodes_.empty() || !host->stacking_candidates_.empty()) host->any_stacking_dirty_in_sync_ = true;
  if (std::erase_if(host->top_layers_, [v](const TopLayerMount& m) { return m.view == v; }) > 0u) {
    host->top_layers_dirty_ = true;
  }
  host->a11y_node_destroyed(id);
  host->cancel_scroll_snap(id);
  host->erase_pending_scroll(id);
  host->scrollers_.erase(v);
  if (v->sg_dirty_slot >= 0) host->sg_dirty_[static_cast<size_t>(v->sg_dirty_slot)] = nullptr;
  if (v->sg != nullptr) host->sg_dead_.push_back(v->sg);
  for (QuickNodeView* c : v->children) {
    if (c->parent == v) c->parent = nullptr;  // survivors are relinked by their new parent
  }
  if (QuickNodeView* parent = v->parent; parent != nullptr) {
    unlink_from_parent(*v);
    host->schedule_paint_order(*parent);
    mark_children_dirty(*parent);
    if (parent->fading_edge_length > 0.0f || parent->raster.captures_subtree || quick_captures_subtree(*parent))
      host->bump_paint(*parent);
    else { host->mark_dirty(*parent); host->bump_capturing_ancestors(*parent); }
  }
  if (host->focused_ == id) host->focused_ = 0u;
  delete v;
  v = nullptr;
  if (!host->tearing_down_) host->owner_->update();
}

void NvQtQuickItem::Impl::Adapter::set_children(const host::NodeGeometry&, QuickNodeView** parent_view,
                                                 std::span<QuickNodeView** const> kids) {
  QuickNodeView& parent = parent_view != nullptr ? **parent_view : host->root_;
  // Children dropped here are orphans until another parent claims them (or they die): never
  // leave them pointing at a list that no longer holds them.
  for (QuickNodeView* old : parent.children) {
    if (old->parent == &parent) old->parent = nullptr;
  }
  std::erase_if(parent.paint_order, [](const QuickNodeView* p) { return p == nullptr || p->stacking_host_id == 0u; });
  parent.children.clear();
  for (uint32_t i = 0; i < kids.size(); ++i) {
    QuickNodeView* k = *kids[i];
    if (QuickNodeView* previous = k->parent; previous != nullptr && previous != &parent) {
      unlink_from_parent(*k);
      host->schedule_paint_order(*previous);
      mark_children_dirty(*previous);
      host->mark_dirty(*previous);
    }
    k->parent = &parent;
    k->order = i;
    k->slot = i;
    parent.children.push_back(k);
  }
  host->schedule_paint_order(parent);
  if (!host->promoted_nodes_.empty() || !host->stacking_candidates_.empty()) host->any_stacking_dirty_in_sync_ = true;
  mark_children_dirty(parent);
  host->sync_subtree_native_items(parent);
  if (parent.fading_edge_length > 0.0f || parent.raster.captures_subtree || quick_captures_subtree(parent)) {
    host->bump_paint(parent);
  } else {
    host->mark_dirty(parent);
  }
}

void NvQtQuickItem::Impl::move_record(QuickNodeView& v, const host::NodeGeometry& node) {
  const QRectF local = qrect(node.local);
  const QRectF content = qrect(node.content);
  const bool repaint = local.size() != v.local.size() || content != v.paint.content_box;
  if (local != v.base_local && !promoted_nodes_.empty()) any_stacking_dirty_in_sync_ = true;
  v.base_local = local; v.local = local; v.transform = node.transform; v.paint.content_box = content;
  sync_stacking(v, node.index); refresh_sticky(v, node.index); sync_subtree_native_items(v);
  if (repaint) bump_paint(v);
  else { mark_dirty(v); bump_capturing_ancestors(v); }
}

void NvQtQuickItem::Impl::update_record(QuickNodeView& v, const host::NodeData& node) {
  bool repaint = !v.synced;
  const QRectF local = qrect(node.local);
  if (local.size() != v.local.size()) repaint = true;
  if (local != v.base_local && !promoted_nodes_.empty()) any_stacking_dirty_in_sync_ = true;
  v.base_local = local;
  v.local = local;
  v.transform = node.transform;
  const bool next_dn = node.display_none, next_vis = !node.display_none && !node.visibility_hidden;
  if (v.display_none != next_dn || v.visible != next_vis) { v.display_none = next_dn; v.visible = next_vis; repaint = true; if (!next_vis && focused_ == v.id) focused_ = 0u; }
  v.opacity = node.visual.opacity;

  const bool visual_changed = resolve_visual(v.paint.visual, node, v.applied);
  const QRectF content = qrect(node.content);
  const bool overflow_clips =
      node.visual.overflow_x != NV_OVERFLOW_VISIBLE || node.visual.overflow_y != NV_OVERFLOW_VISIBLE;
  if (visual_changed || content != v.paint.content_box || overflow_clips != v.paint.clip_rounded) {
    v.paint.content_box = content;
    v.paint.clip_rounded = overflow_clips;
    repaint = true;
  }
  if (resolve_content(v.paint, v.applied, node)) {
    repaint = true;
  }
  sync_stacking(v, node.index);

  v.scrollable = node.scrollable();
  if (v.is_rtl != node.is_rtl) { v.is_rtl = node.is_rtl; if (v.fading_edge_length > 0.0f) repaint = true; }
  v.clips = overflow_clips || v.scrollable;
  if (v.scrollable) {
    scrollers_.insert(&v);
    v.scroll_axes = (node.has_scroll || node.kind == host::NodeKind::Scroll) ? node.scroll.axes
                    : (host::is_scrollable_overflow(node.visual.overflow_x) &&
                       host::is_scrollable_overflow(node.visual.overflow_y))
                        ? NV_SCROLL_AXES_BOTH
                    : host::is_scrollable_overflow(node.visual.overflow_x) ? NV_SCROLL_AXES_HORIZONTAL
                                                                           : NV_SCROLL_AXES_VERTICAL;
    v.overscroll_behavior_x = node.scroll.overscroll_behavior_x;
    v.overscroll_behavior_y = node.scroll.overscroll_behavior_y;
    v.scroll_paging = node.scroll.paging;
    v.scroll_snap_axis = node.scroll.scroll_snap_axis;
    v.wants_scroll_snap = node.wants(NV_SCROLL_EVENT_SNAP);
    v.wants_scroll_prepare = node.wants(NV_SCROLL_EVENT_PREPARE);
    if (!v.has_scroll_snap()) cancel_scroll_snap(v.id);
    if (v.fading_edge_length != node.scroll.fading_edge_length) {
      v.fading_edge_length = node.scroll.fading_edge_length;
      repaint = true;
    }
    if (node.scroll.requested_seq == 0u) {
      v.last_requested_seq = 0u;
    } else if (node.scroll.requested_seq != v.last_requested_seq) {
      v.last_requested_seq = node.scroll.requested_seq;
      v.requested_x = node.scroll.requested_x;
      v.requested_y = node.scroll.requested_y;
      v.request_pending = true;
      erase_pending_scroll(v.id);
    }
  } else {
    cancel_scroll_snap(v.id);
    scrollers_.erase(&v);
    v.scroll_paging = false;
    v.scroll_snap_axis = NV_SCROLL_SNAP_AXIS_NONE;
    v.wants_scroll_snap = false;
    v.wants_scroll_prepare = false;
    if (v.fading_edge_length != 0.0f) { v.fading_edge_length = 0.0f; repaint = true; }
    v.scroll = QPointF();
    v.last_requested_seq = 0u;
  }

  v.interaction_events = node.interaction.events;
  v.wants_press = node.wants(NV_INTERACTION_EVENT_PRESS);
  v.dom_id.assign(node.debug_id.id);
  v.disabled = node.interaction.disabled;
  v.pointer_events_none = node.pointer_events_none;
  v.hit_outset = node.interaction.hit_outset;
  v.tab_index = node.interaction.tab_index;
  v.captures_text_keys = node.interaction.captures_text_keys;
  v.keep_focus_on_press = node.interaction.keep_focus_on_press;
  const bool native_text = v.native_item != nullptr && native_components_.captures_text_keys(v.primary_slot, v.native_item);
  const bool scene_focus = native_text || (active_scene() != nullptr && active_scene()->reader().facts().focusable_at(node.index) != 0u);
  v.focusable = v.visible && !v.disabled && (scene_focus || node.interaction.focusable ||
                                (v.tab_index.has_value() && *v.tab_index >= 0) ||
                                v.wants_press);
  v.cursor = node.interaction.cursor;
  std::optional<host::AriaRelations> rels;
  if (node.a11y.relations != 0u) rels = host::decode_aria_relations(scene_resource(node.a11y.relations, host::kAriaRelationsKind));
  NodeSemantics sem = node_semantics(node, rels);
  if (active_scene() != nullptr) {
    fill_computed_accessible_name(sem, active_scene()->reader(), scene_tables(), node, rels);
  }
  if (scene_focus) sem.focusable = true;
  if (!v.synced || !(sem == v.sem)) {
    const NodeSemantics before = std::move(v.sem);
    v.sem = std::move(sem);
    if (v.synced) a11y_semantics_changed(v, before);
  }
  v.synced = true;
  refresh_sticky(v, node.index); sync_subtree_native_items(v);
  if (repaint) bump_paint(v);
  else { mark_dirty(v); bump_capturing_ancestors(v); }  // transform / opacity / clip / visibility
}

void NvQtQuickItem::Impl::update_native_semantics(uint32_t node_id, const std::function<void(NodeSemantics&)>& fn) {
  QuickNodeView* v = find(node_id);
  if (v == nullptr || !fn) return;
  const NodeSemantics before = v->sem;
  fn(v->sem);
  v->disabled = v->sem.disabled;
  v->focusable = v->visible && !v->sem.disabled && v->sem.focusable;
  if (v->synced && !(v->sem == before)) a11y_semantics_changed(*v, before);
}

void NvQtQuickItem::Impl::on_frame0_booted() {
  cancel_scroll_snap();
  clear_pending_scrolls();
  saved_keyboard_scrolls_.clear();
  saved_flickable_scrolls_.clear();
  focused_ = 0u;
  top_layers_.clear();
  top_layers_dirty_ = true;
  root_.synced = false;
}

// --- NvQtQuickItem ----------------------------------------------------------------------------

NvQtQuickItem::NvQtQuickItem(QQuickItem* parent)
    : QQuickItem(parent), impl_(std::make_unique<Impl>(this, QtHostConfig{})) {
  setFlag(ItemHasContents, true);
  setFlag(ItemIsFocusScope, true);
  setFlag(ItemAcceptsInputMethod, true);
  setAcceptedMouseButtons(Qt::LeftButton | Qt::RightButton | Qt::MiddleButton);
  setAcceptHoverEvents(true);
  setAcceptTouchEvents(true);
  setActiveFocusOnTab(true);
  install_quick_accessible_factory();
}

NvQtQuickItem::~NvQtQuickItem() = default;

int NvQtQuickItem::registerQmlType() { return qmlRegisterType<NvQtQuickItem>("Nv", 1, 0, "NvSurface"); }

QtHost& NvQtQuickItem::host() noexcept { return *impl_; }

bool NvQtQuickItem::registerNativeViewComponent(std::unique_ptr<QtQuickNativeViewComponent> component) {
  return register_qt_native_component(*impl_, std::move(component));
}

bool NvQtQuickItem::loadDylib(const QString& path) {
  const bool was_loaded = impl_->is_loaded();
  if (!impl_->load_dylib(path.toStdString())) return false;
  if (impl_->dylib_path_ != path) {
    impl_->dylib_path_ = path;
    Q_EMIT dylibPathChanged();
  }
  if (!was_loaded) Q_EMIT appLoadedChanged();
  return true;
}

bool NvQtQuickItem::hotReload(const QString& path) {
  const QString target = path.isEmpty() ? impl_->dylib_path_ : path;
  return !target.isEmpty() && impl_->reload_dylib(target.toStdString());
}

bool NvQtQuickItem::connectPaired(const QString& uri, const QString& token) {
  const bool was_loaded = impl_->is_loaded();
  if (!impl_->connect_paired(uri.toStdString(), token.toStdString())) return false;
  if (was_loaded != impl_->is_loaded()) Q_EMIT appLoadedChanged();
  return true;
}

void NvQtQuickItem::disconnectPaired() {
  const bool was_loaded = impl_->is_loaded();
  impl_->disconnect_paired();
  if (was_loaded != impl_->is_loaded()) Q_EMIT appLoadedChanged();
}

QString NvQtQuickItem::dylibPath() const { return impl_->dylib_path_; }
void NvQtQuickItem::setDylibPath(const QString& path) {
  if (path != impl_->dylib_path_ && !path.isEmpty()) (void)loadDylib(path);
}

quint32 NvQtQuickItem::surfaceId() const noexcept { return impl_->surface_id(); }
void NvQtQuickItem::setSurfaceId(quint32 id) {
  if (id == 0u || id == impl_->surface_id()) return;
  const bool was_loaded = impl_->is_loaded();
  impl_->set_surface_id(id);
  syncDisplayCorners();
  impl_->dylib_path_.clear();
  Q_EMIT surfaceIdChanged();
  if (was_loaded) Q_EMIT appLoadedChanged();
}

quint32 NvQtQuickItem::nodeCount() const { return static_cast<quint32>(impl_->tree_.size()); }
bool NvQtQuickItem::isAppLoaded() const noexcept { return impl_->is_loaded(); }
quint64 NvQtQuickItem::sceneGeneration() const noexcept { return impl_->frame_id_; }

QRectF NvQtQuickItem::nodeRect(uint32_t node_id) const {
  const QuickNodeView* v = impl_->find(node_id);
  if (v == nullptr || v == &impl_->root_) return v != nullptr ? boundingRect() : QRectF();
  return QRectF(impl_->origin_of(*v), v->local.size());
}

std::optional<NodeSemantics> NvQtQuickItem::accessibilityInfoForNodeId(uint32_t node_id) const {
  const QuickNodeView* v = impl_->find(node_id);
  return v != nullptr ? std::optional<NodeSemantics>(v->sem) : std::nullopt;
}

QString NvQtQuickItem::nodeText(uint32_t node_id) const {
  const QuickNodeView* v = impl_->find(node_id);
  if (v == nullptr) return {};
  if (v->native_item != nullptr) {
    if (const QVariant prop = v->native_item->property("nvDisplayText"); prop.isValid()) return prop.toString();
  }
  return v->paint.text;
}

QPointF NvQtQuickItem::scrollOffsetForNode(uint32_t node_id) const {
  const QuickNodeView* v = impl_->find(node_id); return v != nullptr ? v->scroll : QPointF();
}
uint32_t NvQtQuickItem::focusedNodeId() const noexcept { return impl_->focused_; }
SceneGraphStats NvQtQuickItem::sceneGraphStats() const noexcept {
  SceneGraphStats s = impl_->stats_; s.sceneGeneration = impl_->frame_id_; return s;
}
uint64_t NvQtQuickItem::componentRedrawCountForNodeId(uint32_t node_id) const noexcept {
  const QuickNodeView* v = impl_->find(node_id); return v != nullptr ? v->component_redraws : 0u;
}
const QSGNode* NvQtQuickItem::retainedSGNodeForNodeId(const QSGNode* root, uint32_t node_id) noexcept {
  return find_node_sg(root, node_id);
}

void NvQtQuickItem::updatePolish() {
  if (window() != nullptr) impl_->rasterize_dirty(window()->effectiveDevicePixelRatio());
}

QSGNode* NvQtQuickItem::updatePaintNode(QSGNode* old_node, UpdatePaintNodeData*) {
  if (window() == nullptr) return old_node;
  return sync_scene_graph(old_node, *impl_, *window());
}

void NvQtQuickItem::releaseResources() {
  // Qt deletes the item's node tree (and with it every wrapper and texture) on the render thread.
  impl_->reset_scene_graph();
  if (window() != nullptr) impl_->schedule_frame();  // re-rasterize and rebuild every queued record
}

void NvQtQuickItem::syncDisplayCorners() {
  if (impl_ == nullptr) return;
  QQuickWindow* win = window();
  if (win != bound_window_.data()) {
    if (QWindow* prev = bound_window_.data(); prev != nullptr) {
      disconnect(prev, &QWindow::widthChanged, this, &NvQtQuickItem::syncDisplayCorners);
      disconnect(prev, &QWindow::heightChanged, this, &NvQtQuickItem::syncDisplayCorners);
    }
    disconnect(window_state_conn_);
    bound_window_ = win;
    window_state_conn_ = win != nullptr
                             ? connect(win, &QWindow::windowStateChanged, this, &NvQtQuickItem::syncDisplayCorners)
                             : QMetaObject::Connection{};
    if (win != nullptr) {
      connect(win, &QWindow::widthChanged, this, &NvQtQuickItem::syncDisplayCorners);
      connect(win, &QWindow::heightChanged, this, &NvQtQuickItem::syncDisplayCorners);
    }
  }
  const QPointF tl = win != nullptr ? mapToScene(QPointF(0.0, 0.0)) : QPointF(0.0, 0.0);
  (void)impl_->sync_window_display_corners(win, QRectF(tl, QSizeF(width(), height())));
}

void NvQtQuickItem::geometryChange(const QRectF& new_geometry, const QRectF& old_geometry) {
  QQuickItem::geometryChange(new_geometry, old_geometry);
  if (new_geometry.size() != old_geometry.size() && new_geometry.width() > 0.0 && new_geometry.height() > 0.0) {
    const qreal dpr = window() != nullptr ? window()->effectiveDevicePixelRatio() : 0.0;
    impl_->set_surface_size(static_cast<float>(new_geometry.width()), static_cast<float>(new_geometry.height()), static_cast<float>(dpr));
  }
  syncDisplayCorners();
}

void NvQtQuickItem::itemChange(ItemChange change, const ItemChangeData& value) {
  QQuickItem::itemChange(change, value);
  if (change == ItemDevicePixelRatioHasChanged || change == ItemSceneChange) {
    // Textures are rasterized per DPR: repaint every record on the new screen (including detached).
    impl_->bump_paint(impl_->root_);
    impl_->tree_.for_each_view([this](QuickNodeView*& v) { if (v != nullptr) impl_->bump_paint(*v); });
    if (window() != nullptr && width() > 0.0 && height() > 0.0) {
      impl_->set_surface_size(static_cast<float>(width()), static_cast<float>(height()), static_cast<float>(window()->effectiveDevicePixelRatio()));
    }
    syncDisplayCorners();
  }
}

}  // namespace nv::qt
