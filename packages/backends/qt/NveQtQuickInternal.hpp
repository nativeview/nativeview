#pragma once

#include "NveQtPaint.hpp"
#include "NveQtQuickItem.hpp"

#include <nve/host/controlled_text.hpp>
#include <nve/host/retained_tree.hpp>

#include <QAccessible>

#include <cmath>
#include <cstdint>
#include <span>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>

class QQuickWindow;

namespace nve::qt {

class NodeSG;

/// Text-input state of a Quick node (the item edits it; the app controls it through
/// `ControlledText`).
struct QuickInput {
  bool multiline = false;
  bool secure = false;
  bool read_only = false;
  uint32_t max_length = 0u;  // 0 = unlimited
  QString placeholder;
  QString edit;     // shown text
  int caret = 0;    // in UTF-16 units of `edit`
  QString preedit;  // live IME composition (painted, never dispatched)
  bool composing = false;
  bool pending_change_after_compose = false;
  host::ControlledText control;
};

/// What a record's `NodeSG` shows, rasterized on the GUI thread (`updatePolish`): text shaping,
/// fonts, and blurs never run on the render thread, which only uploads these images.
struct QuickRaster {
  QImage painted;     // the node's box (null: nothing, or a `solid` background)
  QImage foreground;  // optional `PaintLayer::Foreground` pass above children (null when inactive)
  QImage shadow;      // outer box shadows reaching past the box (null: none)
  QRectF shadow_rect;
  bool solid = false;        // a plain `paint.visual.background` rect
  uint64_t generation = 0u;  // the `paint_generation` rasterized (0: never)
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
  int32_t z = 0;

  QRectF local;  // relative to the parent's box (before its scroll offset)
  bool top_layer = false;
  QPointF top_layer_pos;  // viewport origin when hoisted as an open top-layer overlay
  NodePaint paint;
  qreal opacity = 1.0;
  bool visible = true;
  bool clips = false;  // `overflow` != visible, or a scroll container

  bool is_input = false;
  QuickInput input;

  bool scrollable = false;
  uint8_t scroll_axes = NVE_SCROLL_AXES_VERTICAL;
  uint8_t overscroll_behavior_x = NVE_OVERSCROLL_BEHAVIOR_AUTO;
  uint8_t overscroll_behavior_y = NVE_OVERSCROLL_BEHAVIOR_AUTO;
  QPointF scroll;  // runtime offset (published `scroll_offsets`)
  float requested_x = NAN;
  float requested_y = NAN;
  uint32_t last_requested_seq = 0u;
  bool request_pending = false;

  uint32_t interaction_events = 0u;
  bool wants_press = false;
  bool focusable = false;
  bool disabled = false;
  std::optional<int16_t> tab_index;
  uint8_t cursor = NVE_CURSOR_KIND_AUTO;
  std::string dom_id;
  std::string href;
  NodeSemantics sem;
  bool synced = false;

  uint8_t primary_slot = NVE_PRIMARY_SLOT_NONE;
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

  [[nodiscard]] bool wants(NveInteractionEvent kind) const noexcept {
    return !disabled && (interaction_events & host::event_set_bit(kind)) != 0u;
  }
  [[nodiscard]] bool activatable() const noexcept { return !disabled && (wants_press || !href.empty()); }
};

/// `v`'s child list or its children's paint order changed (scene graph relink + pick order).
inline void mark_children_dirty(QuickNodeView& v) noexcept {
  v.children_dirty = true;
  v.pick_order_dirty = true;
}

/// Paint order of siblings: z-index, then scene order.
[[nodiscard]] inline bool paints_before(const QuickNodeView* a, const QuickNodeView* b) noexcept {
  return a->z != b->z ? a->z < b->z : a->order < b->order;
}

class NveQtQuickItem::Impl final : public QtHost {
 public:
  Impl(NveQtQuickItem* owner, QtHostConfig config);
  ~Impl() override;

  struct Adapter : QtBatchAdapterBase<Adapter, Impl, QuickNodeView, QQuickItem*, QtQuickSyncContext> {
    using Base = QtBatchAdapterBase<Adapter, Impl, QuickNodeView, QQuickItem*, QtQuickSyncContext>;
    using Base::Base;
    static QQuickItem** native_slot(QuickNodeView* v) noexcept { return &v->native_item; }
    QtQuickSyncContext sync_ctx() const noexcept { return QtQuickSyncContext{host->owner_}; }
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
  /// Deepest visible record under an item-local point, in reverse paint order.
  [[nodiscard]] QuickNodeView* pick(QPointF item_pos);

  // --- Input (NveQtQuickInput.cpp) -----------------------------------------------------------
  void press(QPointF pos);
  void release(QPointF pos);
  void hover(QPointF pos, bool inside);
  bool wheel(QPointF pos, QPointF delta);
  bool key(QKeyEvent& event);
  bool key_release(QKeyEvent& event);
  void ime(QInputMethodEvent& event);
  [[nodiscard]] QVariant ime_query(Qt::InputMethodQuery query) const;
  void set_focus(uint32_t id);
  void edit_input(QuickNodeView& v, const QString& text, int caret);

  // --- Top layer (NveQtQuickTopLayer.cpp) ------------------------------------------------------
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
  void settle_overlay_focus();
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

  // --- Accessibility (NveQtQuickAccessible.cpp) ------------------------------------------------
  /// Registered accessible interface of node `id` (created on first use; ROOT = the item's).
  [[nodiscard]] QAccessibleInterface* a11y_node(uint32_t id);
  void a11y_node_destroyed(uint32_t id);
  void a11y_semantics_changed(QuickNodeView& v, const NodeSemantics& before);
  void a11y_focused(uint32_t id);

  NveQtQuickItem* owner_;
  QString dylib_path_;
  host::ComponentRegistry<QtPaintContext, QQuickItem*, QtQuickSyncContext> native_components_;
  host::RetainedTree<Adapter> tree_;
  Adapter adapter_{this};
  /// A mounted open overlay (paint order, bottom -> top): its record and ABI item.
  struct TopLayerMount {
    QuickNodeView* view = nullptr;
    NveOverlayItem item{};
  };
  QuickNodeView root_;  // the ROOT node: background, semantics, top-level children
  std::vector<TopLayerMount> top_layers_;
  bool top_layers_dirty_ = false;
  host::OverlayFocusRestore modal_focus_;
  bool settling_focus_ = false;    // `settle_overlay_focus` re-entrancy guard
  /// `step_tab` scratch, reused: a tab stop (sort key, visit order) and the sorted-children stack.
  struct TabStop {
    int32_t key = 0;
    uint32_t seq = 0u;
    QuickNodeView* view = nullptr;
  };
  std::vector<TabStop> tab_stops_;
  std::vector<QuickNodeView*> tab_kids_;
  std::unordered_set<QuickNodeView*> scrollers_;
  std::vector<QuickNodeView*> sg_dirty_;  // records to update next (null: destroyed since queued)
  std::vector<NodeSG*> sg_dead_;          // wrappers of destroyed records (deleted render-side)
  std::unordered_map<uint32_t, QAccessible::Id> a11y_ids_;
  SceneGraphStats stats_;
  uint64_t frame_id_ = 0u;
  bool scene_changed_ = false;
  bool tearing_down_ = false;

  // Input state.
  uint32_t focused_ = 0u;
  uint32_t pressed_ = 0u;           // press target (activation on release over it)
  std::vector<uint32_t> hovered_;   // hovered path, root-most first

  void invalidate_node_paint(uint32_t node_id) noexcept override;

 protected:
  void clear_views() override;
  size_t sync_views(const host::RuntimeSceneGuard& scene) override;
  void after_sync() override;
  void on_frame0_booted() override;
  void force_resync() noexcept override { tree_.force_resync(); }

 private:
  void move_record(QuickNodeView& v, const host::NodeGeometry& node);
  void update_record(QuickNodeView& v, const host::NodeData& node);
  void update_input(QuickNodeView& v, const host::NodeData& node);
  void rasterize(QuickNodeView& v, qreal dpr);
};

/// Installs (once) the factory exposing `NveQtQuickItem` and its nodes to accessibility.
void install_quick_accessible_factory();

// --- Scene graph (NveQtSGBuilder.cpp; render thread, GUI thread blocked) ----------------------

/// Builds / updates the retained `QSGNode` tree from the records: deletes wrappers of destroyed
/// records, updates dirty records (O(changed)), and relinks child lists whose order changed.
/// Returns the root (`old_root` reused when non-null; null = Qt dropped the old tree: rebuild).
QSGNode* sync_scene_graph(QSGNode* old_root, NveQtQuickItem::Impl& impl, QQuickWindow& window);
[[nodiscard]] const QSGNode* find_node_sg(const QSGNode* root, uint32_t node_id) noexcept;

/// Paints a text input's content (edited text or placeholder, secure bullets, IME preedit,
/// caret when focused) into its content box (GUI thread).
void paint_input(QPainter& p, const QRectF& box, const QuickNodeView& v, bool focused);

}  // namespace nve::qt
