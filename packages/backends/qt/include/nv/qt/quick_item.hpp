#pragma once

#include <nv/qt/host.hpp>
#include <nv/qt/semantics.hpp>

#include <QPointF>
#include <QPointer>
#include <QQuickItem>
#include <QRectF>
#include <QString>
#include <QWindow>

#include <cstdint>
#include <memory>
#include <optional>

class QSGNode;

namespace nv::qt {

/// Telemetry of the retained Qt Scene Graph (cumulative, read on the GUI thread).
struct SceneGraphStats {
  uint64_t syncCount = 0u;          // `updatePaintNode` passes that had work
  uint64_t sceneGeneration = 0u;    // published runtime frame last mirrored
  uint32_t retainedNodes = 0u;      // live node wrappers in the SG tree
  uint64_t nodesUpdated = 0u;       // node wrappers whose properties were updated
  uint64_t nodesReused = 0u;        // ... of which already existed (retained across frames)
  uint64_t nodesMoved = 0u;         // records whose box alone changed (`move`: nothing decoded)
  uint64_t textRasterizations = 0u;
  uint64_t componentRasterizations = 0u;
  uint64_t boxRasterizations = 0u;  // boxes without content (rounded / border / shadows)
  uint64_t solidRectNodes = 0u;     // plain backgrounds drawn without a texture
  uint64_t texturesReused = 0u;     // dirty nodes whose painted texture was still valid
};

/// Qt Quick host (`QQuickItem` on the retained Qt Scene Graph) for any NV app: one `QtHost`
/// runtime surface mirrored by `RetainedTree` into GUI-thread node records, which
/// `updatePaintNode` turns into a retained `QSGNode` tree (transform / opacity / clip / scroll
/// per node; plain backgrounds as rect nodes; boxes, text and paint-component plugins as textures
/// painted by the same code as the Widgets host, re-rasterized only when they change). Input: mouse
/// press / links, hover + cursors, wheel scrolling, focus, keyboard activation, text editing with
/// IME; accessibility exposes every node as a `QAccessibleInterface`.
class NvQtQuickItem : public QQuickItem {
  Q_OBJECT

  Q_PROPERTY(QString dylibPath READ dylibPath WRITE setDylibPath NOTIFY dylibPathChanged)
  Q_PROPERTY(quint32 surfaceId READ surfaceId WRITE setSurfaceId NOTIFY surfaceIdChanged)
  Q_PROPERTY(quint32 nodeCount READ nodeCount NOTIFY sceneChanged)
  Q_PROPERTY(bool appLoaded READ isAppLoaded NOTIFY appLoadedChanged)
  Q_PROPERTY(quint64 sceneGeneration READ sceneGeneration NOTIFY sceneChanged)

 public:
  explicit NvQtQuickItem(QQuickItem* parent = nullptr);
  ~NvQtQuickItem() override;
  NvQtQuickItem(const NvQtQuickItem&) = delete;
  NvQtQuickItem& operator=(const NvQtQuickItem&) = delete;

  /// Registers `NvSurface` in the QML module `Nv 1.0`.
  static int registerQmlType();

  /// The runtime surface: app sources, state, props, hot patches, input dispatch, pumping.
  [[nodiscard]] QtHost& host() noexcept;

  /// Registers a `QQuickItem`-backed `NativeViewComponent` plugin on this Quick surface.
  bool registerNativeViewComponent(std::unique_ptr<QtQuickNativeViewComponent> component);

  Q_INVOKABLE bool loadDylib(const QString& path);
  /// State-preserving hot reload of the loaded (or another) `cdylib`; a failure keeps the app.
  Q_INVOKABLE bool hotReload(const QString& path = {});
  Q_INVOKABLE bool connectPaired(const QString& uri, const QString& token);
  Q_INVOKABLE void disconnectPaired();

  [[nodiscard]] QString dylibPath() const;
  void setDylibPath(const QString& path);
  [[nodiscard]] quint32 surfaceId() const noexcept;
  void setSurfaceId(quint32 id);
  [[nodiscard]] quint32 nodeCount() const;
  [[nodiscard]] bool isAppLoaded() const noexcept;
  [[nodiscard]] quint64 sceneGeneration() const noexcept;

  /// Deepest visible node under an item-local point (paint order, z-index, clips, scroll offsets,
  /// visibility); `0` when none. `interactive_only`: the nearest node taking input instead.
  [[nodiscard]] uint32_t hitTestNode(QPointF item_pos, bool interactive_only = false) const;
  /// Item-local rect of a node (scroll offsets of its ancestors applied); empty when absent.
  [[nodiscard]] QRectF nodeRect(uint32_t node_id) const;
  [[nodiscard]] std::optional<NodeSemantics> accessibilityInfoForNodeId(uint32_t node_id) const;
  /// Text shown by a text or native-component node (via `nvDisplayText`).
  [[nodiscard]] QString nodeText(uint32_t node_id) const;
  [[nodiscard]] QPointF scrollOffsetForNode(uint32_t node_id) const;
  /// Focused node (`0` when none).
  [[nodiscard]] uint32_t focusedNodeId() const noexcept;
  [[nodiscard]] SceneGraphStats sceneGraphStats() const noexcept;
  /// Redraws scheduled for a node's `QtPaintComponent` plugins.
  [[nodiscard]] uint64_t componentRedrawCountForNodeId(uint32_t node_id) const noexcept;
  /// Retained node wrapper of `node_id` in the tree `updatePaintNode` returned (tests).
  [[nodiscard]] static const QSGNode* retainedSGNodeForNodeId(const QSGNode* root, uint32_t node_id) noexcept;

  class Impl;  // NvQtQuickInternal.hpp
  /// Null while the item is being destroyed (accessibility may query nodes during teardown).
  [[nodiscard]] Impl* impl() noexcept { return impl_.get(); }

 Q_SIGNALS:
  void dylibPathChanged();
  void surfaceIdChanged();
  void appLoadedChanged();
  void sceneChanged();

 protected:
  /// GUI thread, before each scene-graph sync: rasterizes the dirty records (text, shadows,
  /// paint components) so the render thread only uploads textures.
  void updatePolish() override;
  QSGNode* updatePaintNode(QSGNode* old_node, UpdatePaintNodeData* data) override;
  /// The item leaves its window: Qt deletes the node tree; forget every wrapper pointer.
  void releaseResources() override;
  void geometryChange(const QRectF& new_geometry, const QRectF& old_geometry) override;
  void itemChange(ItemChange change, const ItemChangeData& value) override;
  void mousePressEvent(QMouseEvent* event) override;
  void mouseMoveEvent(QMouseEvent* event) override;
  void mouseReleaseEvent(QMouseEvent* event) override;
  void hoverMoveEvent(QHoverEvent* event) override;
  void hoverLeaveEvent(QHoverEvent* event) override;
  void mouseUngrabEvent() override;
  void touchEvent(QTouchEvent* event) override;
  void touchUngrabEvent() override;
  void wheelEvent(QWheelEvent* event) override;
  /// Trackpad native gestures (`QNativeGestureEvent`): `QQuickItem` has no dedicated handler.
  bool event(QEvent* event) override;
  void keyPressEvent(QKeyEvent* event) override;
  void keyReleaseEvent(QKeyEvent* event) override;
  void inputMethodEvent(QInputMethodEvent* event) override;
  void focusOutEvent(QFocusEvent* event) override;

 public:
  [[nodiscard]] QVariant inputMethodQuery(Qt::InputMethodQuery query) const override;  // public in QQuickItem

 private:
  void syncDisplayCorners();
  QPointer<QWindow> bound_window_;
  QMetaObject::Connection window_state_conn_;
  std::unique_ptr<Impl> impl_;
};

}  // namespace nv::qt
