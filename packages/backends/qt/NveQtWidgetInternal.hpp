#pragma once

#include "NveQtPaint.hpp"
#include "NveQtText.hpp"
#include "NveQtWidget.hpp"

#include <nve/host/controlled_text.hpp>
#include <nve/host/retained_tree.hpp>

#include <QImage>
#include <QLineEdit>
#include <QPlainTextEdit>
#include <QString>

#include <cmath>
#include <cstdint>
#include <span>
#include <string>
#include <unordered_set>
#include <vector>

class QScrollArea;

namespace nve::qt {

struct QtNodeView;

/// Native widget family of a node; the `RetainedTree` subtag, so a change recreates the view.
enum class NativeKind : uint32_t { Node, LineEdit, TextEdit, Scroll, NativeComponent };

inline NativeKind core_native_kind(const host::NodeData& node, bool realizing_paint) noexcept {
  if (realizing_paint) return NativeKind::Node;
  if (node.kind == host::NodeKind::TextInput)
    return node.input.multiline ? NativeKind::TextEdit : NativeKind::LineEdit;
  return node.scrollable() ? NativeKind::Scroll : NativeKind::Node;
}

inline constexpr const char* kNodeIdProperty = "nveNodeId";

/// Node id of `w` or its nearest node-view ancestor (0: none).
[[nodiscard]] inline uint32_t node_id_at_or_above(const QWidget* w) noexcept {
  for (; w != nullptr; w = w->parentWidget()) {
    if (const QVariant id = w->property(kNodeIdProperty); id.isValid()) return static_cast<uint32_t>(id.toULongLong());
  }
  return 0u;
}

/// Pixel rect of a (sealed) layout rect, rounding edges (not sizes) so adjacent nodes never gap.
[[nodiscard]] inline QRect pixel_rect(const NveLayoutRect& r) noexcept {
  const auto px = [](float v) { return static_cast<int>(std::lround(v)); };
  const int x0 = px(r.x), y0 = px(r.y);
  return QRect(x0, y0, std::max(0, px(r.x + r.width) - x0), std::max(0, px(r.y + r.height) - y0));
}
/// On a scroll view's content widget: its `QtNodeView*` (as `quintptr`).
inline constexpr const char* kScrollOwnerProperty = "nveScrollOwner";

// --- Hooks the node widgets call (NveQtWidgetReconciler.cpp) -----------------------------------
void view_hover(QtNodeView* view, NveInteractionEvent kind, QPointF pos);
void view_focus(QtNodeView* view, bool focused);
/// Dispatches `KeyDown` / `KeyUp` from `view` (walking up to key-subscribed ancestors); may destroy `view`.
void view_key(QtNodeView* view, NveInteractionEvent kind, const QKeyEvent& event, bool composing);
/// Press / link activation (node-local point); may destroy the view: touch nothing afterwards.
void view_activate(QtNodeView* view, QPointF pos);

/// Custom-painted frame of one node: background, inset shadows, content, border; press, hover,
/// focus and keyboard activation; accessible through its node's semantics.
class NveQtNodeWidget final : public QWidget, public SemanticsCarrier {
 public:
  NveQtNodeWidget(QtNodeView* view, QWidget* parent);
  /// Called when the view is destroyed (the widget may outlive it until `deleteLater`).
  void detach() noexcept { view_ = nullptr; }

  void set_visual(const BoxVisual& visual, const QRectF& content_box, bool clip_rounded);
  /// Content (`QtHost::resolve_content`); call `update()` after changing it.
  [[nodiscard]] NodePaint& edit_paint() noexcept { return paint_; }

  [[nodiscard]] const NodePaint& paint() const noexcept { return paint_; }
  [[nodiscard]] NodeContent content() const noexcept { return paint_.content; }
  [[nodiscard]] const QString& text() const noexcept { return paint_.text; }
  [[nodiscard]] const QtTextStyle& text_style() const noexcept { return paint_.style; }
  [[nodiscard]] const QImage& image() const noexcept { return paint_.image; }
  [[nodiscard]] uint8_t fit() const noexcept { return paint_.fit; }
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
  void mouseMoveEvent(QMouseEvent* event) override;
  void enterEvent(QEnterEvent* event) override;
  void leaveEvent(QEvent* event) override;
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
class NveQtForegroundWidget final : public QWidget {
 public:
  NveQtForegroundWidget(QtNodeView* view, QWidget* parent);
  void detach() noexcept { view_ = nullptr; }

 protected:
  void paintEvent(QPaintEvent* event) override;

 private:
  QtNodeView* view_;
};

/// Outer box shadows of a node, a sibling stacked right below it (a widget cannot paint outside
/// its own rect). Transparent for input.
class NveQtShadowWidget final : public QWidget {
 public:
  explicit NveQtShadowWidget(QWidget* parent);
  /// `box`: the node's rect in the parent's coordinates.
  void set_shadow(const BoxVisual& visual, const QRectF& box);
  [[nodiscard]] const BoxVisual& visual() const noexcept { return visual_; }

 protected:
  void paintEvent(QPaintEvent* event) override;

 private:
  BoxVisual visual_;
  QRectF box_;  // in parent coordinates
};

/// Single-line text input (IME-aware: composition is never clobbered or dispatched mid-preedit).
class NveQtLineEdit final : public QLineEdit {
 public:
  NveQtLineEdit(QtNodeView* view, QWidget* parent);
  void detach() noexcept { view_ = nullptr; }
  [[nodiscard]] bool composing() const noexcept { return composing_; }

 protected:
  void inputMethodEvent(QInputMethodEvent* event) override;
  void keyPressEvent(QKeyEvent* event) override;
  void keyReleaseEvent(QKeyEvent* event) override;
  void focusInEvent(QFocusEvent* event) override;
  void focusOutEvent(QFocusEvent* event) override;
  void enterEvent(QEnterEvent* event) override;
  void leaveEvent(QEvent* event) override;

 private:
  QtNodeView* view_;
  bool composing_ = false;
  bool in_ime_ = false;
  bool pending_change_after_compose_ = false;
};

/// Multi-line text input.
class NveQtTextEdit final : public QPlainTextEdit {
 public:
  NveQtTextEdit(QtNodeView* view, QWidget* parent);
  void detach() noexcept { view_ = nullptr; }
  [[nodiscard]] bool composing() const noexcept { return composing_; }

 protected:
  void inputMethodEvent(QInputMethodEvent* event) override;
  void keyPressEvent(QKeyEvent* event) override;
  void keyReleaseEvent(QKeyEvent* event) override;
  void focusInEvent(QFocusEvent* event) override;
  void focusOutEvent(QFocusEvent* event) override;
  void enterEvent(QEnterEvent* event) override;
  void leaveEvent(QEvent* event) override;

 private:
  QtNodeView* view_;
  bool composing_ = false;
  bool in_ime_ = false;
  bool pending_change_after_compose_ = false;
};

/// One retained node view: its widgets and every binding it owns (no side tables).
struct QtNodeView {
  NveQtWidget::Impl* host = nullptr;
  uint32_t id = 0u;  // packed `NodeId`
  NativeKind kind = NativeKind::Node;
  QWidget* widget = nullptr;          // the node's widget (owned)
  NveQtNodeWidget* frame = nullptr;   // painted frame (Node, Scroll); null for inputs
  QScrollArea* scroll = nullptr;      // Scroll
  QWidget* content = nullptr;         // where children are placed
  NveQtLineEdit* line = nullptr;      // LineEdit
  NveQtTextEdit* text_edit = nullptr; // TextEdit
  NveQtShadowWidget* shadow = nullptr;          // outer shadows (owned), null when none
  NveQtForegroundWidget* foreground = nullptr;  // optional `PaintLayer::Foreground` overlay above children

  NveLayoutRect local{};
  int32_t z = 0;
  uint32_t order = 0u;  // index in the parent's scene children
  bool visible = true;
  bool top_layer = false;
  NodeSemantics sem;
  std::string dom_id;
  std::string href;
  uint32_t interaction_events = 0u;
  uint32_t drag_events = 0u;
  uint8_t drag_accept = 0u;
  uint8_t drop_effect = 0u;
  uint32_t drag_session_id = 0u;
  bool wants_press = false;
  bool hovered = false;
  BoxVisual visual;
  bool clips = false;   // `overflow` != visible (rounded frames mask their children)
  QColor text_color;    // inputs: the style sheet's text color

  // Scroll: sequence-gated programmatic targets applied once, after content extents.
  float requested_x = NAN;
  float requested_y = NAN;
  uint32_t last_requested_seq = 0u;
  bool request_pending = false;
  uint8_t axes = NVE_SCROLL_AXES_VERTICAL;
  uint8_t overscroll_behavior_x = NVE_OVERSCROLL_BEHAVIOR_AUTO;
  uint8_t overscroll_behavior_y = NVE_OVERSCROLL_BEHAVIOR_AUTO;
  bool scrolling_programmatically = false;

  bool synced = false;  // updated at least once

  // Text input (controlled value).
  host::ControlledText text;
  uint32_t max_length = 0u;

  uint8_t primary_slot = NVE_PRIMARY_SLOT_NONE;
  AppliedResources applied;
  uint64_t redraw_count = 0u;  // `QtPaintComponent` repaints
};

class NveQtWidget::Impl final : public QtHost {
 public:
  Impl(NveQtWidget* owner, QtHostConfig config);
  ~Impl() override;

  /// `RetainedTree` adapter (NveQtWidgetReconciler.cpp / NveQtWidget.cpp).
  struct Adapter : QtBatchAdapterBase<Adapter, Impl, QtNodeView, QWidget*, QtWidgetSyncContext> {
    using Base = QtBatchAdapterBase<Adapter, Impl, QtNodeView, QWidget*, QtWidgetSyncContext>;
    using Base::Base;
    static QWidget** native_slot(QtNodeView* v) noexcept { return &v->widget; }
    QtWidgetSyncContext sync_ctx() const noexcept { return QtWidgetSyncContext{host->content_root_}; }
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
  void on_text_edited(QtNodeView& view);
  void on_submit(QtNodeView& view);
  // Top layer (NveQtWidgetTopLayer.cpp).
  class PressFilter;
  void install_top_layer();
  void teardown_top_layer();
  /// Primary pointer DOWN at owner `(x, y)` over node `hit`: light dismiss per
  /// `host::TopLayerPolicy::press_outcome`; `true` when a modal swallows the press.
  bool press_top_layer(float x, float y, uint32_t hit);
  /// Drops a destroyed view from the open / previous overlay lists.
  void forget_overlay(QtNodeView* v) noexcept;
  /// Marks `w`'s subtree inert (`kInertProperty`: no accessibility, skipped by the modal Tab trap).
  void set_inert(QWidget* w, bool inert);
  /// `w` lies outside every inert subtree of the owner.
  [[nodiscard]] bool in_active_layer(const QWidget* w) const noexcept;
  [[nodiscard]] uint32_t focused_node() const noexcept;
  /// Tab / Backtab while a modal is open: cycles focus within the active layer; `false` when no
  /// modal is open (normal focus chain).
  bool trap_tab(bool next);
  /// After a sync: the shared `host::settle_overlay_focus` (opener restore, modal trap, blur out of
  /// a closed modal; a blur focuses the owner so keys still reach the root).
  void settle_overlay_focus();
  [[nodiscard]] std::optional<QColor> scrim_color(size_t index) const;
  void resize_layers(const QSize& size);
  [[nodiscard]] uint32_t next_drag_session_id() noexcept { return ++drag_session_seq_; }

  NveQtWidget* owner_;
  QWidget* content_root_ = nullptr;
  std::vector<QtNodeView*> open_overlays_;  // mounted overlay roots (last handoff)
  std::vector<QtNodeView*> prev_overlays_;  // scratch: the handoff before
  std::vector<QWidget*> scrim_pool_;        // owned `NveQtScrimWidget`s
  size_t active_scrim_count_ = 0u;
  std::unique_ptr<QObject> press_filter_;  // a `PressFilter` on the application
  host::OverlayFocusRestore modal_focus_;
  host::ComponentRegistry<QtPaintContext, QWidget*, QtWidgetSyncContext> native_components_;
  host::RetainedTree<Adapter> tree_;
  Adapter adapter_{this};
  /// Scroll views whose content extent (or programmatic target) may have changed this sync:
  /// their children, a child's box, their own size, or their scroll settings.
  std::unordered_set<QtNodeView*> scroll_dirty_;
  std::vector<NveScrollOffset> published_scroll_offsets_;
  std::unordered_set<QWidget*> restack_;
  NodeSemantics root_sem_;
  bool root_synced_ = false;
  QColor root_background_{Qt::transparent};
  uint64_t reconcile_update_count_ = 0u;
  uint64_t reconcile_move_count_ = 0u;
  uint32_t drag_session_seq_ = 0u;
  bool tearing_down_ = false;

  void invalidate_node_paint(uint32_t node_id) noexcept override;

 protected:
  void clear_views() override;
  size_t sync_views(const host::RuntimeSceneGuard& scene) override;
  void after_sync() override;
  void on_frame0_booted() override;
  void force_resync() noexcept override { tree_.force_resync(); }

 private:
  friend struct Adapter;
  void place(QtNodeView& v, const host::NodeGeometry& node);
  void apply_box(QtNodeView& v, const host::NodeGeometry& node);
  void update_geometry(QtNodeView& v, const host::NodeData& node);
  void update_visual(QtNodeView& v, const host::NodeData& node);
  void update_content(QtNodeView& v, const host::NodeData& node);
  void sync_foreground_overlay(QtNodeView& v);
  void update_text_input(QtNodeView& v, const host::NodeData& node);
  void update_scroll(QtNodeView& v, const host::NodeData& node);
  void update_interaction(QtNodeView& v, const host::NodeData& node);
  void apply_semantics(QtNodeView& v, const host::NodeData& node);
  void restack(QWidget* container);
  /// `container` (a node's content widget) is a scroll view's content: recompute its extent.
  void mark_scroll_extent(QWidget* container);
  void update_scroll_extents(QtNodeView& v);
};

}  // namespace nve::qt
