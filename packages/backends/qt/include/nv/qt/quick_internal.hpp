#pragma once

#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>

#include <nv/host/retained_tree.hpp>
#include <nv/host/stacking.hpp>
#include <nv/host/sticky.hpp>

#include <QAccessible>
#include <QMatrix4x4>

#include <cmath>
#include <cstdint>
#include <span>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>

class QQuickWindow;
class QTimer;

namespace nv::qt {

[[nodiscard]] inline QMatrix4x4 mat4_to_qmat4(const host::Mat4& m) noexcept {
  return QMatrix4x4(m.m[0], m.m[4], m.m[8], m.m[12], m.m[1], m.m[5], m.m[9], m.m[13],
                    m.m[2], m.m[6], m.m[10], m.m[14], m.m[3], m.m[7], m.m[11], m.m[15]);
}

class NodeSG;

/// What a record's `NodeSG` shows, rasterized on the GUI thread (`updatePolish`): text shaping,
/// fonts, and blurs never run on the render thread, which only uploads these images.
struct QuickRaster {
  QImage painted;       // the node's box (null: nothing, or a `solid` background)
  QRectF painted_rect;  // logical bounds of `painted` in node-local space (empty -> `QRectF(0, 0, size)`)
  QImage foreground;    // optional `PaintLayer::Foreground` pass above children (null when inactive)
  QImage shadow;        // outer box shadows reaching past the box (null: none)
  QRectF shadow_rect;
  bool solid = false;            // a plain `paint.visual.background` rect
  bool captures_subtree = false; // `painted` already composites this node + its visible children
  uint64_t generation = 0u;      // the `paint_generation` rasterized (0: never)
  qreal dpr = 0.0;
};

/// GUI-thread record of one node: everything `updatePaintNode` and input handling need. Built by
/// the `RetainedTree` adapter; read by the scene-graph builder while the GUI thread is blocked.
struct QuickNodeView {
  uint32_t id = 0u;
  QuickNodeView* parent = nullptr;
  std::vector<QuickNodeView*> children;  // scene order until a child leaves (swap-removed)
  uint32_t order = 0u;  // scene order among the siblings (paint order ties)
  uint32_t slot = 0u;   // index in `parent->children`
  int64_t paint_rank = 0;
  int32_t layout_order = 0;
  uint32_t stacking_host_id = 0u;
  uint8_t stacking_barrier_bits = 0u;
  bool ordered_container = false, ordered_container_known = false;
  QuickNodeView* paint_host = nullptr;
  std::vector<QuickNodeView*> paint_order;

  QRectF local;  // relative to the parent's box (before its scroll offset)
  QRectF base_local;
  QRectF promoted_base_local, promoted_local;
  [[nodiscard]] const QRectF& effective_local() const noexcept { return stacking_host_id != 0u ? promoted_local : local; }
  host::StickyConstraint sticky{};
  QPointF sticky_offset;
  host::Transform2D transform;  // `nv.transform`, composed into the node's `QSGTransformNode`
  bool top_layer = false;
  QPointF top_layer_pos;  // viewport origin when hoisted as an open top-layer overlay
  NodePaint paint;
  qreal opacity = 1.0;
  bool display_none = false;
  bool visible = true;
  bool clips = false;  // `overflow` != visible, or a scroll container

  bool scrollable = false;
  bool is_rtl = false;
  bool scroll_paging = false;
  uint8_t scroll_snap_axis = NV_SCROLL_SNAP_AXIS_NONE;
  bool wants_scroll_snap = false;
  [[nodiscard]] bool has_scroll_snap() const noexcept {
    return scroll_paging || scroll_snap_axis != NV_SCROLL_SNAP_AXIS_NONE;
  }
  bool wants_scroll_prepare = false;
  uint8_t scroll_axes = NV_SCROLL_AXES_VERTICAL;
  uint8_t overscroll_behavior_x = NV_OVERSCROLL_BEHAVIOR_AUTO;
  uint8_t overscroll_behavior_y = NV_OVERSCROLL_BEHAVIOR_AUTO;
  float fading_edge_length = 0.0f;
  QPointF scroll;  // runtime offset (published `scroll_offsets`)
  float requested_x = NAN;
  float requested_y = NAN;
  uint32_t last_requested_seq = 0u;
  bool request_pending = false;

  uint32_t interaction_events = 0u;
  bool wants_press = false;
  bool focusable = false;
  bool captures_text_keys = false;
  bool keep_focus_on_press = false;  // `Interaction.keep_focus_on_press`: a press never moves focus
  bool disabled = false;
  bool pointer_events_none = false;
  host::HitOutset hit_outset{};
  std::optional<int16_t> tab_index;
  uint8_t cursor = NV_CURSOR_KIND_AUTO;
  std::string dom_id;
  NodeSemantics sem;
  bool synced = false;

  uint8_t primary_slot = NV_PRIMARY_SLOT_NONE;
  QQuickItem* native_item = nullptr;  // optional `QtQuickNativeViewComponent` child item
  AppliedResources applied;           // re-decode resources only on change
  uint64_t component_redraws = 0u;

  // Scene-graph bookkeeping (render side reads; GUI side bumps).
  uint64_t paint_generation = 1u;  // bumped when anything painted changes
  QuickRaster raster;              // `paint_generation` rasterized (GUI thread)
  bool children_dirty = true;      // child list / paint order changed (render side clears)
  // GUI side: `children` topmost first for picking, re-sorted when `pick_order_dirty`.
  std::vector<QuickNodeView*> pick_order;
  bool pick_order_dirty = true;
  int32_t sg_dirty_slot = -1;      // index in `Impl::sg_dirty_`, -1 when not queued
  NodeSG* sg = nullptr;            // owned by the SG tree's index

  [[nodiscard]] bool wants(NvInteractionEvent kind) const noexcept {
    return !disabled && (interaction_events & host::event_set_bit(kind)) != 0u;
  }
  [[nodiscard]] bool activatable() const noexcept { return !disabled && wants_press; }
};

/// `v`'s child list or its children's paint order changed (scene graph relink + pick order).
inline void mark_children_dirty(QuickNodeView& v) noexcept {
  v.children_dirty = true;
  v.pick_order_dirty = true;
}

/// Paint order of siblings: CSS 2.1 Appendix E `paint_rank` (Step 8 above static at z=0),
/// then Flexbox/Grid `order` when the parent is ordered, then scene order.
[[nodiscard]] inline bool paints_before(const QuickNodeView* a, const QuickNodeView* b) noexcept {
  if (a->paint_rank != b->paint_rank) return a->paint_rank < b->paint_rank;
  if (a->parent != nullptr && a->parent->ordered_container && a->layout_order != b->layout_order) {
    return a->layout_order < b->layout_order;
  }
  return a->order < b->order;
}

/// Refreshes `v.paint_rank`, `v.layout_order`, and `v.ordered_container`; returns `{parent_dirty, self_dirty}`.
[[nodiscard]] inline std::pair<bool, bool> sync_quick_stacking(QuickNodeView& v, const host::SceneReader* sr,
                                                               const host::SceneTables& tables, uint32_t idx) noexcept {
  const int64_t next_rank = sr != nullptr ? host::classify_stacking_node(*sr, tables, idx).paint_rank() : int64_t{0};
  const int32_t next_order = sr != nullptr ? host::node_layout_order(*sr, tables, idx) : 0;
  const bool next_ordered = sr != nullptr && host::is_ordered_layout_container(*sr, tables, idx);
  const bool p_dirty = v.synced && (v.paint_rank != next_rank || v.layout_order != next_order);
  const bool s_dirty = v.synced && v.ordered_container != next_ordered;
  v.paint_rank = next_rank; v.layout_order = next_order; v.ordered_container = next_ordered;
  return {p_dirty, s_dirty};
}

/// Returns `true` when any non-top-layer painted child of `v` uses a non-normal `mix-blend-mode`.
[[nodiscard]] inline bool quick_has_blended_child(const QuickNodeView& v) noexcept {
  const auto& list = !v.paint_order.empty() ? v.paint_order : v.children;
  for (const QuickNodeView* c : list) {
    if (c != nullptr && !c->top_layer && c->paint.visual.mix_blend_mode != NV_BLEND_MODE_NORMAL) return true;
  }
  return false;
}

/// Returns `true` when any non-top-layer painted child of `v` carries `Visual::backdrop_filter`.
[[nodiscard]] inline bool quick_has_backdrop_filter_child(const QuickNodeView& v) noexcept {
  const auto& list = !v.paint_order.empty() ? v.paint_order : v.children;
  for (const QuickNodeView* c : list) {
    if (c != nullptr && !c->top_layer && !c->paint.visual.backdrop_filter.empty()) return true;
  }
  return false;
}

/// Scroll content extent of `v` (including RTL negative child origins).
[[nodiscard]] inline QSizeF quick_scroll_content_size_of(const QuickNodeView& v) noexcept {
  qreal min_x = 0.0, cw = v.local.width(), ch = v.local.height();
  for (const QuickNodeView* c : v.children) {
    if (c == nullptr || c->top_layer || c->display_none) continue;
    if (v.is_rtl) min_x = std::min(min_x, c->local.left());
    cw = std::max(cw, c->local.right());
    ch = std::max(ch, c->local.bottom());
  }
  if (v.is_rtl) cw = std::max(cw, v.local.width() - min_x);
  return QSizeF(cw, ch);
}

/// Returns `true` when `v` is a scroll container with active fading-edge stops on at least one axis.
[[nodiscard]] inline bool quick_has_active_fading_edge(const QuickNodeView& v) noexcept {
  if (!v.scrollable || !(v.fading_edge_length > 0.0f) || !(v.local.width() > 0.0) || !(v.local.height() > 0.0)) {
    return false;
  }
  const QSizeF content = quick_scroll_content_size_of(v);
  return host::resolve_scroll_fading_stops_rtl(
             static_cast<float>(v.scroll.x()), static_cast<float>(v.scroll.y()),
             static_cast<float>(content.width()), static_cast<float>(content.height()),
             static_cast<float>(v.local.width()), static_cast<float>(v.local.height()),
             v.fading_edge_length,
             v.scroll_axes == NV_SCROLL_AXES_HORIZONTAL || v.scroll_axes == NV_SCROLL_AXES_BOTH,
             v.scroll_axes == NV_SCROLL_AXES_VERTICAL || v.scroll_axes == NV_SCROLL_AXES_BOTH,
             v.is_rtl)
      .active();
}

/// Returns `true` when `v` must composite itself + its subtree into one offscreen `QImage`
/// (`mask_image`, `filter`, active fading-edge scroll mask, or a direct child using
/// `mix-blend-mode` / `backdrop-filter`).
[[nodiscard]] inline bool quick_captures_subtree(const QuickNodeView& v) noexcept {
  return v.paint.visual.has_mask_image() || !v.paint.visual.filter.empty() ||
         quick_has_active_fading_edge(v) || quick_has_blended_child(v) ||
         quick_has_backdrop_filter_child(v);
}

/// Rasterizes `v` and its entire visible non-top-layer child subtree into one premultiplied HiDPI
/// `QImage`, honoring child `mix-blend-mode` (including W3C HSL modes) and applying `v`'s own
/// `mask_image` across the full subtree. Writes the logical bounding rect into `*out_rect` if given.
[[nodiscard]] QImage rasterize_quick_subtree_image(const QuickNodeView& v, qreal dpr,
                                                   const QtPaintRegistry* components = nullptr,
                                                   QRectF* out_rect = nullptr);

/// Evaluates `v`'s 3D projective hit-test step under `parent_mat`. Returns `false` when the entire
/// subtree is culled or uninvertible; sets `local`, `child_mat`, and `backface_culled` otherwise.
inline bool pick_step_3d(const QuickNodeView& v, QPointF p, const host::Mat4& parent_mat, QPointF& local,
                         host::Mat4& child_mat, bool& backface_culled) noexcept {
  const QRectF& loc = v.effective_local();
  const float w = static_cast<float>(loc.width()), h = static_cast<float>(loc.height());
  const host::Mat4 shifted = parent_mat * host::Mat4::translation(static_cast<float>(loc.x()), static_cast<float>(loc.y()));
  const host::Mat4 own_mat = v.transform.has_transform_ops() ? shifted * v.transform.matrix_3d(w, h) : shifted;
  backface_culled = v.transform.is_backface_hidden() && own_mat.is_backface(w * 0.5f, h * 0.5f);
  if (backface_culled && !v.transform.is_preserve_3d()) return false;
  float ux = 0.0f, uy = 0.0f;
  if (!own_mat.unproject_2d(static_cast<float>(p.x()), static_cast<float>(p.y()), ux, uy)) {
    if (!v.transform.is_preserve_3d()) return false;
  } else {
    local = QPointF(ux, uy);
  }
  child_mat = v.transform.is_preserve_3d() ? own_mat : own_mat.flatten_z();
  host::Mat4 persp{};
  if (v.transform.child_perspective_matrix(0.0f, 0.0f, w, h, persp)) child_mat = child_mat * persp;
  child_mat = child_mat * host::Mat4::translation(static_cast<float>(-v.scroll.x()), static_cast<float>(-v.scroll.y()));
  return true;
}

class NvQtQuickItem::Impl final : public QtHost {
 public:
  Impl(NvQtQuickItem* owner, QtHostConfig config);
  ~Impl() override;

  struct Adapter : QtBatchAdapterBase<Adapter, Impl, QuickNodeView, QQuickItem*, QtQuickSyncContext> {
    using Base = QtBatchAdapterBase<Adapter, Impl, QuickNodeView, QQuickItem*, QtQuickSyncContext>;
    using Base::Base;
    static QQuickItem** native_slot(QuickNodeView* v) noexcept { return &v->native_item; }
    QtQuickSyncContext sync_ctx() const noexcept { return QtQuickSyncContext{host->owner_, host}; }
    uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables, uint32_t index) const noexcept;
    Handle adopt_mounted(uint32_t id, uint8_t primary_slot, QQuickItem* item, QtQuickNativeViewComponent*);
    QQuickItem* detach_unmounted(uint32_t id, Handle& view);
    void sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables, Handle& view,
                          uint32_t index);
    Handle create(const host::NodeData& node);
    void update(Handle& view, const host::NodeData& node);
    void move(Handle& view, const host::NodeGeometry& node);
    void update_root(const host::NodeData& node);
    void destroy(uint32_t id, Handle& view);
    void set_children(const host::NodeGeometry& parent, Handle* parent_view, std::span<Handle* const> kids);
    void set_top_layers(std::span<const host::TopLayerEntry<Handle>> entries);
  };

  [[nodiscard]] QuickNodeView* find(uint32_t id) noexcept;
  [[nodiscard]] const QuickNodeView* find(uint32_t id) const noexcept;
  [[nodiscard]] QuickNodeView* find_by_dom_id(std::string_view dom_id) noexcept;
  /// Marks `v` for the next `updatePaintNode` and schedules it (polish first: O(1), queued once).
  void mark_dirty(QuickNodeView& v);
  void bump_paint(QuickNodeView& v);
  void bump_capturing_ancestors(QuickNodeView& v);
  /// GUI thread (`updatePolish`): rasterizes every queued record whose paint is stale at `dpr`.
  void rasterize_dirty(qreal dpr);
  /// Qt dropped (or will drop) the scene graph: no record keeps a wrapper pointer, all are queued.
  void reset_scene_graph();
  /// Render thread (GUI thread blocked): `stale` records were shown before their paint was
  /// rasterized; they stay queued and a polish + update is posted to the GUI thread.
  void defer_upload(std::span<QuickNodeView* const> stale);
  /// GUI thread: rasterize the queued records (`polish`) and sync them (`update`).
  void schedule_frame();
  /// Item-local origin of `v`'s box (ancestors' positions and scroll offsets applied).
  [[nodiscard]] QPointF origin_of(const QuickNodeView& v) const;
  /// Synchronizes `v->native_item` transform, visibility, and opacity against ancestors (`QuickRaster.cpp`).
  void sync_native_item_transform(QuickNodeView& v);
  void sync_subtree_native_items(QuickNodeView& v);
  /// Deepest visible record under an item-local point, in reverse paint order.
  [[nodiscard]] QuickNodeView* pick(QPointF item_pos);

  // --- Input (QuickInput.cpp) -----------------------------------------------------------
  /// Forwards one OS sample to the core pointer stage as an untargeted raw sample, and moves the focus if it is the
  /// press that does (`host::FocusPress`); returns the `NV_POINTER_OUTCOME_*` bits.
  uint32_t pointer(NvInteractionEvent kind, QPointF pos, uint32_t id, uint8_t type, uint8_t button,
                   uint16_t buttons, uint64_t timestamp_us = 0u);
  /// Gives the sample to the core, or answers 0 when a native component has the pointer.
  uint32_t resolve_pointer(NvInteractionEvent kind, QPointF pos, uint32_t id, uint8_t type, uint8_t button,
                           uint16_t buttons, uint64_t timestamp_us);
  /// Cancels every active touch in the core (the OS cancelled or another item took the grab).
  void cancel_touches();
  void update_cursor(QPointF pos, bool inside);
  bool wheel(QPointF pos, QPointF delta, uint64_t timestamp_us = 0u);
  [[nodiscard]] bool is_subtree_disabled(const QuickNodeView& v) const noexcept;
  [[nodiscard]] QSizeF scroll_content_size(const QuickNodeView& v) const noexcept;
  void schedule_scroll_snap(uint32_t node_id);
  void settle_scroll_snap(uint32_t node_id);
  void cancel_scroll_snap(uint32_t node_id = 0u) noexcept;
  bool key(QKeyEvent& event);
  bool key_release(QKeyEvent& event);
  bool handle_paste_shortcut(const QuickNodeView* focused, uint32_t flags);
  void handle_selection_pointer(NvInteractionEvent kind, QPointF pos, uint64_t ts_us, bool is_touch,
                                bool shift_extend = false);
  bool handle_selection_key(const QKeyEvent& event);
  void ime(QInputMethodEvent& event);
  [[nodiscard]] QVariant ime_query(Qt::InputMethodQuery query) const;
  void set_focus(uint32_t id);
  bool register_quick_native_component(std::unique_ptr<QtQuickNativeViewComponent> component) override {
    return register_qt_native_component(*this, std::move(component));
  }
  void update_native_semantics(uint32_t node_id, const std::function<void(NodeSemantics&)>& fn) override;

  // --- Top layer (QuickTopLayer.cpp) ------------------------------------------------------
  /// Tab / Backtab: next focusable in tab order (positive `tab_index` first, then scene DFS),
  /// scoped to the runtime's `topmost_modal` fact plus the overlays above it; `true` when handled
  /// (a modal owns Tab even without focusables).
  bool step_tab(bool forward);
  /// `v` lies under the topmost modal (content or an overlay painted below it): hidden from
  /// accessibility, never disabled.
  [[nodiscard]] bool is_inert(const QuickNodeView& v) const noexcept;
  /// Accessible children of `v`: its scene children; the root also exposes the mounted overlays
  /// after them (hoisted out of their scene parent, still in the accessibility tree).
  [[nodiscard]] size_t a11y_child_count(const QuickNodeView& v) const noexcept;
  [[nodiscard]] QuickNodeView* a11y_child(const QuickNodeView& v, size_t index) const noexcept;
  /// After the outermost sync: the shared `host::settle_overlay_focus` (opener restore, modal trap,
  /// blur out of a closed modal).
  bool settle_overlay_focus();  // `false`: a focus callback destroyed the host
  /// `host::TopLayerTree` over the retained records' parent links (`in_active_layer`).
  struct ViewTree {
    const Impl& impl;
    [[nodiscard]] bool is_within(uint32_t node, uint32_t ancestor) const noexcept {
      for (const QuickNodeView* v = impl.find(node); v != nullptr; v = v->parent) {
        if (v->id == ancestor) return true;
      }
      return false;
    }
  };

  // --- Accessibility (QuickAccessible.cpp) ------------------------------------------------
  /// Registered accessible interface of node `id` (created on first use; ROOT = the item's).
  [[nodiscard]] QAccessibleInterface* a11y_node(uint32_t id);
  void a11y_node_destroyed(uint32_t id);
  void a11y_semantics_changed(QuickNodeView& v, const NodeSemantics& before);
  void a11y_focused(uint32_t id);

  NvQtQuickItem* owner_;
  QString dylib_path_;
  host::ComponentRegistry<QtPaintContext, QQuickItem*, QtQuickSyncContext> native_components_;
  host::RetainedTree<Adapter> tree_;
  Adapter adapter_{this};
  /// A mounted open overlay (paint order, bottom -> top): its record and ABI item.
  struct TopLayerMount {
    QuickNodeView* view = nullptr;
    NvOverlayItem item{};
  };
  QuickNodeView root_;  // the ROOT node: background, semantics, top-level children
  std::vector<TopLayerMount> top_layers_;
  bool top_layers_dirty_ = false;
  host::OverlayFocusRestore modal_focus_;
  std::unordered_set<QuickNodeView*> scrollers_;
  host::StickyScrollIndex sticky_index_;
  std::unordered_set<uint32_t> promoted_nodes_, stacking_candidates_, comp_anim_sc_nodes_;
  std::unordered_map<uint32_t, std::vector<uint32_t>> promoted_by_host_;
  std::vector<uint32_t> stacking_candidates_scratch_;
  std::unordered_set<QuickNodeView*> pending_paint_order_;
  bool any_stacking_dirty_in_sync_ = false;
  std::vector<QuickNodeView*> sg_dirty_;  // records to update next (null: destroyed since queued)
  std::vector<NodeSG*> sg_dead_;          // wrappers of destroyed records (deleted render-side)
  std::unordered_map<uint32_t, QAccessible::Id> a11y_ids_;
  SceneGraphStats stats_;
  uint64_t frame_id_ = 0u;
  size_t native_item_count_ = 0u;
  bool scene_changed_ = false;
  bool tearing_down_ = false;

  // Input state.
  uint32_t focused_ = 0u;
  std::vector<std::pair<uint32_t, uint8_t>> touches_;  // active (id, pointer_type) contacts (cancelled on ungrab)
  std::unordered_set<uint32_t> yielded_native_pointers_;
  bool mouse_pressed_ = false;           // a mouse button is down (an ungrab then cancels it)
  host::CanvasTextSelection selection_;
  std::vector<QuickNodeView*> sel_views_scratch_;
  std::vector<host::SelectableTextNode> sel_nodes_scratch_;
  std::vector<uint8_t> focusable_facts_;  // live `SceneFact::Focusable` per slot
  QTimer* scroll_settle_timer_ = nullptr;
  uint32_t pending_snap_node_ = 0u;
  uint32_t drag_snap_node_ = 0u;
  struct SavedQuickScroll {
    uint32_t scroller_id = 0u;
    float saved_y = 0.0f;
    float last_revealed_y = 0.0f;
  };
  struct SavedFlickableScroll {
    QPointer<QQuickItem> item;
    double saved_y = 0.0;
    double last_revealed_y = 0.0;
  };
  std::vector<SavedQuickScroll> saved_keyboard_scrolls_;
  std::vector<SavedFlickableScroll> saved_flickable_scrolls_;

  [[nodiscard]] bool is_node_focusable(const QuickNodeView& v) const noexcept {
    if (!v.visible || v.disabled) return false;
    const uint32_t idx = host::node_index(v.id);
    return v.focusable || (idx < focusable_facts_.size() && focusable_facts_[idx] != 0u);
  }

  void invalidate_node_paint(uint32_t node_id) noexcept override;

 protected:
  void clear_views() override;
  size_t sync_views(const host::RuntimeSceneGuard& scene) override;
  void after_sync() override;
  void on_frame0_booted() override;
  bool on_keyboard_reveal_requested(float keyboard_height_dp, bool os_adjusts_resize) override;
  void on_keyboard_reveal_restore() override;
  void force_resync() noexcept override { tree_.force_resync(); }
  [[nodiscard]] std::vector<uint64_t> native_table_keys(std::vector<uint64_t> keys) const override {
    return native_components_.table_keys(std::move(keys));
  }
  bool drain_native_leaf_measure_dirty() noexcept override {
    return runtime_session() != nullptr &&
           native_components_.drain_leaf_measure_dirty(leaf_measurers(), *runtime_session());
  }
  [[nodiscard]] QScreen* host_screen() const noexcept override;
  [[nodiscard]] bool wants_scroll_prepare(uint32_t node_id) const noexcept override {
    const QuickNodeView* v = find(node_id);
    return v != nullptr && v->scrollable && v->wants_scroll_prepare && !is_subtree_disabled(*v);
  }
  [[nodiscard]] bool has_scroll_node(uint32_t node_id) const noexcept override {
    const QuickNodeView* v = find(node_id);
    return v != nullptr && v->scrollable && !is_subtree_disabled(*v);
  }

 private:
  void sync_stacking(QuickNodeView& v, uint32_t idx);
  void sync_ordered_container(QuickNodeView& v, uint32_t idx);
  void set_promoted_host(QuickNodeView& v, uint32_t next_host);
  void forget_stacking_node(uint32_t nid, QuickNodeView* v);
  void clear_stacking_state();
  void begin_stacking_sync(const host::SceneReader& scene);
  void schedule_paint_order(QuickNodeView& v);
  void reconcile_stacking_promotions(const host::SceneReader& scene);
  void rebuild_paint_order(QuickNodeView& host_view, const host::SceneReader* scene);
  void move_record(QuickNodeView& v, const host::NodeGeometry& node);
  void refresh_sticky(QuickNodeView& v, uint32_t index);
  void refresh_all_sticky(const host::SceneReader& scene);
  void update_sticky_for_scroller(uint32_t scroller_id, float sx, float sy);
  void update_record(QuickNodeView& v, const host::NodeData& node);
  void rasterize(QuickNodeView& v, qreal dpr);
};

/// Installs (once) the factory exposing `NvQtQuickItem` and its nodes to accessibility.
void install_quick_accessible_factory();

// --- Scene graph (SGBuilder.cpp; render thread, GUI thread blocked) ----------------------

/// Builds / updates the retained `QSGNode` tree from the records: deletes wrappers of destroyed
/// records, updates dirty records (O(changed)), and relinks child lists whose order changed.
/// Returns the root (`old_root` reused when non-null; null = Qt dropped the old tree: rebuild).
QSGNode* sync_scene_graph(QSGNode* old_root, NvQtQuickItem::Impl& impl, QQuickWindow& window);
[[nodiscard]] const QSGNode* find_node_sg(const QSGNode* root, uint32_t node_id) noexcept;

}  // namespace nv::qt
