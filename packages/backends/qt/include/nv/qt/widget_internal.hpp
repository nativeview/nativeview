#pragma once

#include <nv/qt/paint.hpp>
#include <nv/qt/text.hpp>
#include <nv/qt/widget.hpp>

#include <nv/host/filter_stages.hpp>
#include <nv/host/retained_tree.hpp>
#include <nv/host/sticky.hpp>

#include <QPointer>
#include <QString>

#include <cmath>
#include <cstdint>
#include <span>
#include <string>
#include <unordered_set>
#include <vector>

class QScrollArea;
class QTimer;

namespace nv::qt {

struct QtNodeView;

/// Native widget family of a node; the `RetainedTree` subtag, so a change recreates the view.
enum class NativeKind : uint32_t { Node, Scroll, NativeComponent };

inline NativeKind core_native_kind(const host::NodeData& node, bool realizing_paint) noexcept {
  if (realizing_paint) return NativeKind::Node;
  return node.scrollable() ? NativeKind::Scroll : NativeKind::Node;
}

inline constexpr const char* kNodeIdProperty = "nvNodeId";

/// Node id of `w` or its nearest node-view ancestor (0: none).
[[nodiscard]] inline uint32_t node_id_at_or_above(const QWidget* w) noexcept {
  for (; w != nullptr; w = w->parentWidget()) {
    if (const QVariant id = w->property(kNodeIdProperty); id.isValid()) return static_cast<uint32_t>(id.toULongLong());
  }
  return 0u;
}

/// Pixel rect of a (sealed) layout rect, rounding edges (not sizes) so adjacent nodes never gap.
[[nodiscard]] inline QRect pixel_rect(const NvLayoutRect& r) noexcept {
  const auto px = [](float v) { return static_cast<int>(std::lround(v)); };
  const int x0 = px(r.x), y0 = px(r.y);
  return QRect(x0, y0, std::max(0, px(r.x + r.width) - x0), std::max(0, px(r.y + r.height) - y0));
}
/// On a scroll view's content widget: its `QtNodeView*` (as `quintptr`).
inline constexpr const char* kScrollOwnerProperty = "nvScrollOwner";

// --- Hooks the node widgets call (WidgetReconciler.cpp) -----------------------------------
void view_hover(QtNodeView* view, NvInteractionEvent kind, QPointF pos);
void view_focus(QtNodeView* view, bool focused);
/// Dispatches `KeyDown` / `KeyUp` from `view` (walking up to key-subscribed ancestors); may destroy `view`.
bool view_key(QtNodeView* view, NvInteractionEvent kind, const QKeyEvent& event, bool composing,
              uint32_t* out_disposition = nullptr);
/// Dispatches `InteractionEvent::Paste` from Qt clipboard for `view` (or root); returns true iff prevented.
bool view_paste(QtNodeView* view, uint32_t flags);
bool dispatch_qt_widget_clipboard_paste(QtHost& host, uint32_t target, uint32_t flags);
/// Press / link activation (node-local point); may destroy the view: touch nothing afterwards.
void view_activate(QtNodeView* view, QPointF pos);

/// Custom-painted frame of one node: background, inset shadows, content, border; press, hover,
/// focus and keyboard activation; accessible through its node's semantics.
class NvQtNodeWidget final : public QWidget, public SemanticsCarrier {
 public:
  NvQtNodeWidget(QtNodeView* view, QWidget* parent);
  /// Called when the view is destroyed (the widget may outlive it until `deleteLater`).
  void detach() noexcept { view_ = nullptr; }
  void clear_pressed() noexcept { pressed_ = false; }

  void set_visual(const BoxVisual& visual, const QRectF& content_box, bool clip_rounded);
  /// Content (`QtHost::resolve_content`); call `update()` after changing it.
  [[nodiscard]] NodePaint& edit_paint() noexcept { return paint_; }

  [[nodiscard]] const NodePaint& paint() const noexcept { return paint_; }
  [[nodiscard]] NodeContent content() const noexcept { return paint_.content; }
  [[nodiscard]] const QString& text() const noexcept { return paint_.text; }
  [[nodiscard]] const QtTextStyle& text_style() const noexcept { return paint_.style; }
  [[nodiscard]] const BoxVisual& visual() const noexcept { return paint_.visual; }
  [[nodiscard]] QRectF content_box() const noexcept { return paint_.content_box; }

  [[nodiscard]] const NodeSemantics& semantics() const noexcept override;
  void activate() override;
  [[nodiscard]] QList<QPair<QAccessibleInterface*, QAccessible::Relation>> accessible_relations(
      QAccessible::Relation match) const override;
  [[nodiscard]] QAccessibleInterface* active_descendant_interface() const override;

 protected:
  void paintEvent(QPaintEvent* event) override;
  void resizeEvent(QResizeEvent* event) override;
  void mousePressEvent(QMouseEvent* event) override;
  void mouseReleaseEvent(QMouseEvent* event) override;
  void focusInEvent(QFocusEvent* event) override;
  void focusOutEvent(QFocusEvent* event) override;
  void keyPressEvent(QKeyEvent* event) override;
  void keyReleaseEvent(QKeyEvent* event) override;
  void dragEnterEvent(QDragEnterEvent* event) override;
  void dragMoveEvent(QDragMoveEvent* event) override;
  void dragLeaveEvent(QDragLeaveEvent* event) override;
  void dropEvent(QDropEvent* event) override;

 private:
  void update_mask();

  QtNodeView* view_;
  NodePaint paint_;
  bool pressed_ = false;
};

/// Click-through foreground overlay child raised above all children ONLY when a node has an active
/// `PaintLayer::Foreground` component (strictly null/zero-overhead on plain nodes).
class NvQtForegroundWidget final : public QWidget {
 public:
  NvQtForegroundWidget(QtNodeView* view, QWidget* parent);
  void detach() noexcept { view_ = nullptr; }

 protected:
  void paintEvent(QPaintEvent* event) override;

 private:
  QtNodeView* view_;
};

/// Installs, updates or removes the `QGraphicsEffect` painting `v`'s opacity and `nv.transform`
/// on its widget and outer-shadow sibling (LayerEffect.cpp).
void sync_layer_effect(QtNodeView& v);
/// Captures pixels behind `widget` (ancestor backgrounds + earlier siblings), filters them with
/// `visual.backdrop_filter` (edge-clamped), clips to `visual`'s contour, and draws onto `p`.
void paint_widget_backdrop_filter(QPainter& p, QtNodeView& v, const QWidget& widget, const BoxVisual& visual);

/// Outer box shadows of a node, a sibling stacked right below it (a widget cannot paint outside
/// its own rect). Transparent for input.
class NvQtShadowWidget final : public QWidget {
 public:
  explicit NvQtShadowWidget(QWidget* parent);
  /// `box`: the node's rect in the parent's coordinates.
  void set_shadow(const BoxVisual& visual, const QRectF& box);
  [[nodiscard]] const BoxVisual& visual() const noexcept { return visual_; }
  [[nodiscard]] const QRectF& box() const noexcept { return box_; }

 protected:
  void paintEvent(QPaintEvent* event) override;

 private:
  BoxVisual visual_;
  QRectF box_;  // in parent coordinates
};

/// One retained node view: its widgets and every binding it owns (no side tables).
struct QtNodeView {
  NvQtWidget::Impl* host = nullptr;
  uint32_t id = 0u;  // packed `NodeId`
  NativeKind kind = NativeKind::Node;
  QWidget* widget = nullptr;                    // the node's widget (owned)
  NvQtNodeWidget* frame = nullptr;             // painted frame (Node, Scroll); null for native components
  QScrollArea* scroll = nullptr;                // Scroll
  QWidget* content = nullptr;                   // where children are placed
  NvQtShadowWidget* shadow = nullptr;          // outer shadows (owned), null when none
  NvQtForegroundWidget* foreground = nullptr;  // optional `PaintLayer::Foreground` overlay above children

  NvLayoutRect local{};
  NvLayoutRect promoted_local{};  // host-relative box when `stacking_host_id != 0`
  NvLayoutRect top_layer_box{};  // viewport-space box while an open overlay root (`top_layer`)
  host::Transform2D transform{};  // `nv.transform` and opacity, painted by `sync_layer_effect`
  host::StickyConstraint sticky{};
  float sticky_dx = 0.0f;
  float sticky_dy = 0.0f;
  float opacity = 1.0f;
  host::FilterStages filter;  // `Visual::filter`, painted by `sync_layer_effect` (filtered on the CPU)
  int64_t paint_rank = 0;
  int32_t layout_order = 0;
  uint32_t order = 0u;  // index in the parent's scene children
  uint32_t stacking_host_id = 0u;  // promoted stacking host `NodeId`, or 0 when in layout parent
  uint32_t scene_parent_id = 0u;   // logical box parent `NodeId`
  uint8_t stacking_barrier_bits = 0u;
  bool ordered_container = false, ordered_container_known = false, native_has_child_container = false;
  bool display_none = false;
  bool visible = true;
  [[nodiscard]] bool widget_shown() const noexcept {
    return (kind == NativeKind::NativeComponent && !native_has_child_container) ? visible : !display_none;
  }
  bool top_layer = false;
  NodeSemantics sem;
  std::string dom_id;
  uint32_t interaction_events = 0u;
  uint32_t drag_events = 0u;
  uint8_t drag_accept = 0u;
  uint8_t drop_effect = 0u;
  uint32_t drag_session_id = 0u;
  bool wants_press = false;
  bool pointer_events_none = false;
  bool keep_focus_on_press = false;  // `Interaction.keep_focus_on_press`: Tab focus only, never click focus
  bool hovered = false;
  BoxVisual visual;
  bool clips = false;  // `overflow` != visible (rounded frames mask their children)

  // Scroll: sequence-gated programmatic targets applied once, after content extents.
  float requested_x = NAN;
  float requested_y = NAN;
  uint32_t last_requested_seq = 0u;
  bool request_pending = false;
  uint8_t axes = NV_SCROLL_AXES_VERTICAL;
  uint8_t overscroll_behavior_x = NV_OVERSCROLL_BEHAVIOR_AUTO;
  uint8_t overscroll_behavior_y = NV_OVERSCROLL_BEHAVIOR_AUTO;
  float fading_edge_length = 0.0f;
  bool scrolling_programmatically = false;
  bool is_rtl = false;
  float rtl_origin_shift = 0.0f;
  bool scroll_paging = false;
  uint8_t scroll_snap_axis = NV_SCROLL_SNAP_AXIS_NONE;
  bool wants_scroll_snap = false;
  [[nodiscard]] bool has_scroll_snap() const noexcept {
    return scroll_paging || scroll_snap_axis != NV_SCROLL_SNAP_AXIS_NONE;
  }
  bool wants_scroll_prepare = false;
  QTimer* scroll_settle_timer = nullptr;

  bool synced = false;  // updated at least once

  uint8_t primary_slot = NV_PRIMARY_SLOT_NONE;
  AppliedResources applied;
  uint64_t redraw_count = 0u;  // `QtPaintComponent` repaints
};

[[nodiscard]] inline float scroll_parent_rtl_shift(const QWidget* parent) noexcept {
  if (parent == nullptr) return 0.0f;
  const QVariant owner = parent->property(kScrollOwnerProperty);
  if (!owner.isValid()) return 0.0f;
  const auto* sc = reinterpret_cast<const QtNodeView*>(owner.value<quintptr>());
  return sc != nullptr ? sc->rtl_origin_shift : 0.0f;
}

inline void place_node_widget(QtNodeView& n) {
  if (n.top_layer || n.widget == nullptr) return;
  const NvLayoutRect& base = n.stacking_host_id != 0u ? n.promoted_local : n.local;
  const float rx = scroll_parent_rtl_shift(n.widget->parentWidget());
  const NvLayoutRect r{base.x + rx + n.sticky_dx, base.y + n.sticky_dy, base.width, base.height};
  n.widget->setGeometry(pixel_rect(r));
  if (n.shadow != nullptr) n.shadow->set_shadow(n.visual, QRectF(r.x, r.y, r.width, r.height));
}

class NvQtWidget::Impl final : public QtHost {
 public:
  Impl(NvQtWidget* owner, QtHostConfig config);
  ~Impl() override;

  /// `RetainedTree` adapter (WidgetReconciler.cpp / Widget.cpp).
  struct Adapter : QtBatchAdapterBase<Adapter, Impl, QtNodeView, QWidget*, QtWidgetSyncContext> {
    using Base = QtBatchAdapterBase<Adapter, Impl, QtNodeView, QWidget*, QtWidgetSyncContext>;
    using Base::Base;
    static QWidget** native_slot(QtNodeView* v) noexcept { return &v->widget; }
    QtWidgetSyncContext sync_ctx() const noexcept { return QtWidgetSyncContext{host->content_root_, host}; }
    uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables, uint32_t index) const noexcept;
    Handle adopt_mounted(uint32_t id, uint8_t primary_slot, QWidget* w, QtWidgetNativeViewComponent* native);
    QWidget* detach_unmounted(uint32_t id, Handle& view);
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

  [[nodiscard]] QtNodeView* find(uint32_t id) noexcept;
  [[nodiscard]] QtNodeView* find_by_dom_id(std::string_view dom_id) noexcept;
  [[nodiscard]] QList<QPair<QAccessibleInterface*, QAccessible::Relation>> accessible_relations_for(
      const QtNodeView& view, QAccessible::Relation match) const;
  [[nodiscard]] QAccessibleInterface* active_descendant_for(const QtNodeView& view) const;
  void on_native_scroll(QtNodeView& view);
  void on_scroll_settled(uint32_t node_id);
  bool register_widget_native_component(std::unique_ptr<QtWidgetNativeViewComponent> component) override {
    return register_qt_native_component(*this, std::move(component));
  }
  void update_native_semantics(uint32_t node_id, const std::function<void(NodeSemantics&)>& fn) override;
  void forward_native_hover(uint32_t node_id, NvInteractionEvent kind, QPointF pos) override;
  void forward_native_focus(uint32_t node_id, bool focused) override;
  bool forward_native_key(uint32_t node_id, NvInteractionEvent kind, const QKeyEvent& event, bool composing) override;
  // Top layer (WidgetTopLayer.cpp).
  class PressFilter;
  void install_top_layer();
  void teardown_top_layer();
  /// Dispatches one untargeted OS pointer sample (`RAW_POINTER`), syncs, and moves the focus if the sample is the press
  /// that does (`host::FocusPress`); returns `NV_POINTER_OUTCOME_*` bits (`CLAIMED | CONSUMED | MODAL_BARRIER` swallows
  /// the Qt event).
  uint32_t dispatch_raw_pointer(NvInteractionEvent kind, float x, float y, uint32_t pointer_id, uint8_t pointer_type,
                                uint8_t button, uint16_t buttons, const NvPointerExt* ext, uint64_t timestamp_us,
                                const QWidget* target_widget = nullptr);
  /// Gives the sample to the core, or answers 0 when a native component has the pointer.
  uint32_t resolve_raw_pointer(NvInteractionEvent kind, float x, float y, uint32_t pointer_id, uint8_t pointer_type,
                               uint8_t button, uint16_t buttons, const NvPointerExt* ext, uint64_t timestamp_us,
                               const QWidget* target_widget);
  void handle_selection_pointer(NvInteractionEvent kind, QPointF pos, uint64_t ts_us, bool is_touch,
                                bool shift_extend = false);
  bool handle_selection_key(const QKeyEvent& event);
  /// Transformed picking, hover, wheel, and mouse retargeting (WidgetPicking.cpp).
  [[nodiscard]] bool has_transformed_nodes() const noexcept { return !transformed_nodes_.empty(); }
  [[nodiscard]] QtNodeView* pick(QPointF surface_pos, QPointF* out_local = nullptr) const;
  [[nodiscard]] bool owns_native_pointer_at(float x, float y, const QWidget* target_widget = nullptr) const noexcept;
  [[nodiscard]] bool map_surface_to_view(const QtNodeView& view, QPointF surface_pos, QPointF& out_local) const noexcept;
  void update_transformed_hover(QPointF surface_pos);
  void clear_transformed_hover();
  [[nodiscard]] bool retarget_transformed_mouse(QWidget* target, QMouseEvent* event, QPointF surface_pos,
                                                bool update_hover = true);
  [[nodiscard]] bool retarget_transformed_wheel(QWidget* target, QWheelEvent* event, QPointF surface_pos);
  /// Cross-parent CSS `z_index` promotion & restacking (WidgetStacking.cpp).
  void sync_stacking_rank(QtNodeView& v, uint32_t index);
  void sync_ordered_container(uint32_t idx, bool& flag, bool& known);
  void set_promoted_host(QtNodeView& v, uint32_t next_host);
  void forget_stacking_node(uint32_t nid, QtNodeView* v);
  [[nodiscard]] const QtNodeView* logical_parent_of(const QtNodeView* v) const noexcept;
  [[nodiscard]] bool is_subtree_disabled(const QtNodeView* v) const noexcept;
  void sync_promoted_disabled_states();
  void reconcile_stacking_promotions(const host::SceneReader& scene);
  void restack_with_scene(QWidget* container, const host::SceneReader* scene);
  bool consume_raw_pointer_release() noexcept override;
  void set_pressed_node(NvQtNodeWidget* n) noexcept {
    if (pressed_node_ && pressed_node_ != n) pressed_node_->clear_pressed();
    pressed_node_ = n;
  }
  void clear_pressed_node(NvQtNodeWidget* n = nullptr) noexcept {
    if (pressed_node_ && (!n || pressed_node_ == n)) { pressed_node_->clear_pressed(); pressed_node_.clear(); }
  }
  /// Drops a destroyed view from the open / previous overlay lists.
  void forget_overlay(QtNodeView* v) noexcept;
  /// Marks `w`'s subtree inert (`kInertProperty`: no accessibility, skipped by the modal Tab trap).
  void set_inert(QWidget* w, bool inert);
  /// `w` lies outside every inert subtree of the owner.
  [[nodiscard]] bool in_active_layer(const QWidget* w) const noexcept;
  [[nodiscard]] uint32_t focused_node() const noexcept;
  void clear_virtual_focus();
  bool focus_virtual_node(uint32_t target_id);
  /// 0: the owner gets the focus, so that keys still reach the root.
  void set_focused_node(uint32_t node);
  bool trap_tab(bool next);
  /// After a sync: the shared `host::settle_overlay_focus` (opener restore, modal trap, blur out of
  /// a closed modal).
  bool settle_overlay_focus();  // `false`: a focus callback destroyed the host
  [[nodiscard]] std::optional<QColor> scrim_color(size_t index) const;
  void resize_layers(const QSize& size);
  [[nodiscard]] uint32_t next_drag_session_id() noexcept { return ++drag_session_seq_; }

  NvQtWidget* owner_;
  QWidget* content_root_ = nullptr;
  bool raw_pointer_handled_release_ = false;
  uint64_t raw_release_gen_ = 0u;
  std::unordered_set<uint32_t> yielded_native_pointers_;
  std::unordered_set<uint32_t> transformed_nodes_;
  QPointer<QWidget> transformed_mouse_grab_;
  QPointer<QWidget> transformed_hover_widget_;
  bool retargeting_mouse_ = false;
  bool retargeting_wheel_ = false;
  std::unordered_set<uint32_t> promoted_nodes_;
  std::unordered_map<uint32_t, std::vector<uint32_t>> promoted_by_host_;
  std::unordered_set<uint32_t> stacking_candidates_;
  std::vector<uint32_t> stacking_candidates_scratch_;
  std::unordered_set<uint32_t> comp_anim_sc_nodes_;
  bool any_stacking_dirty_in_sync_ = false;
  bool root_ordered_container_ = false, root_ordered_known_ = false;
  host::CanvasTextSelection selection_;
  std::vector<QtNodeView*> sel_views_scratch_;
  std::vector<host::SelectableTextNode> sel_nodes_scratch_;
  QPointer<NvQtNodeWidget> pressed_node_;
  std::vector<QtNodeView*> open_overlays_;  // mounted overlay roots (last handoff)
  std::vector<QtNodeView*> prev_overlays_;  // scratch: the handoff before
  std::vector<QWidget*> scrim_pool_;        // owned `NvQtScrimWidget`s
  size_t active_scrim_count_ = 0u;
  std::unique_ptr<QObject> press_filter_;  // a `PressFilter` on the application
  host::OverlayFocusRestore modal_focus_;
  host::ComponentRegistry<QtPaintContext, QWidget*, QtWidgetSyncContext> native_components_;
  host::RetainedTree<Adapter> tree_;
  Adapter adapter_{this};
  host::StickyScrollIndex sticky_index_;
  void apply_visibility(QtNodeView& v, bool display_none, bool visibility_hidden);
  void refresh_sticky(QtNodeView& v, uint32_t index);
  void update_sticky_for_scroller(uint32_t scroller_id, float sx, float sy);
  /// Scroll views whose content extent (or programmatic target) may have changed this sync:
  /// their children, a child's box, their own size, or their scroll settings.
  std::unordered_set<QtNodeView*> scroll_dirty_;
  std::vector<NvScrollOffset> published_scroll_offsets_;
  std::unordered_set<QWidget*> restack_;
  NodeSemantics root_sem_;
  bool root_synced_ = false;
  QColor root_background_{Qt::transparent};
  uint64_t reconcile_update_count_ = 0u;
  uint64_t reconcile_move_count_ = 0u;
  uint32_t drag_session_seq_ = 0u;
  uint32_t virtual_focused_node_ = 0u;
  bool suppressing_native_focus_ = false;
  bool tearing_down_ = false;
  struct SavedKeyboardScroll {
    QPointer<QScrollArea> area;
    int saved_y = 0;
    int last_revealed_y = 0;
  };
  std::vector<SavedKeyboardScroll> saved_keyboard_scrolls_;
  std::vector<const QWidget*> backdrop_capture_stack_;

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
    const QtNodeView* v = const_cast<Impl*>(this)->find(node_id);
    return v != nullptr && v->scroll != nullptr && v->wants_scroll_prepare && !is_subtree_disabled(v) &&
           v->widget != nullptr && v->widget->isEnabled();
  }
  [[nodiscard]] bool has_scroll_node(uint32_t node_id) const noexcept override {
    const QtNodeView* v = const_cast<Impl*>(this)->find(node_id);
    return v != nullptr && v->scroll != nullptr && !is_subtree_disabled(v) && v->widget != nullptr && v->widget->isEnabled();
  }

 private:
  friend struct Adapter;
  void place(QtNodeView& v, const host::NodeGeometry& node);
  void apply_box(QtNodeView& v, const host::NodeGeometry& node);
  void update_geometry(QtNodeView& v, const host::NodeData& node);
  void update_visual(QtNodeView& v, const host::NodeData& node);
  void update_content(QtNodeView& v, const host::NodeData& node);
  void sync_foreground_overlay(QtNodeView& v);
  void update_scroll(QtNodeView& v, const host::NodeData& node);
  void update_interaction(QtNodeView& v, const host::NodeData& node);
  void apply_semantics(QtNodeView& v, const host::NodeData& node);
  void restack(QWidget* container);
  /// `container` (a node's content widget) is a scroll view's content: recompute its extent.
  void mark_scroll_extent(QWidget* container);
  void update_scroll_extents(QtNodeView& v);
};

}  // namespace nv::qt
