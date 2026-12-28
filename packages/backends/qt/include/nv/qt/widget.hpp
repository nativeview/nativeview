#pragma once

#include <nv/qt/host.hpp>
#include <nv/qt/semantics.hpp>

#include <QPointer>
#include <QWidget>
#include <QWindow>

#include <cstdint>
#include <memory>
#include <optional>
#include <span>

namespace nv::qt {

/// Embeddable Qt 6 `QWidget` host: one `libnv_runtime` surface (`QtHost`) mirrored into
/// retained widgets by `RetainedTree` (O(changed) per frame). Every node is an `NvQtNodeWidget`
/// painting its visuals (background, border, radius, inset shadows; outer shadows on a sibling
/// below it) and content (typography-styled text and opt-in `QtPaintComponent` plugins);
/// scroll containers host a `QScrollArea`, and opt-in `QtWidgetNativeViewComponent` plugins mount
/// native `QWidget`s.
/// Press / link / hover / focus / text / submit / scroll events, cursors, z-order, opacity,
/// visibility, clipping, accessibility, live resize, and the `QtHost` app lifecycles.
class NvQtWidget : public QWidget, public SemanticsCarrier {
  Q_OBJECT

 public:
  explicit NvQtWidget(QtHostConfig config = {}, QWidget* parent = nullptr);
  ~NvQtWidget() override;
  NvQtWidget(const NvQtWidget&) = delete;
  NvQtWidget& operator=(const NvQtWidget&) = delete;

  /// The runtime surface: app sources, state, props, hot patches, input dispatch, pumping.
  [[nodiscard]] QtHost& host() noexcept;
  [[nodiscard]] const QtHost& host() const noexcept;

  /// Registers a `QWidget`-backed `NativeViewComponent` plugin on this widget surface.
  bool registerNativeViewComponent(std::unique_ptr<QtWidgetNativeViewComponent> component);

  /// Retained widget of packed node id `nodeId` (the root id maps to `this`; `nullptr` when absent).
  [[nodiscard]] QWidget* nativeWidgetForNodeId(uint32_t nodeId) const;
  /// Packed node id of a mounted widget (`0` when it is not a node view).
  [[nodiscard]] uint32_t nodeIdForNativeWidget(const QWidget* widget) const;
  /// Deepest visible node under `surfacePos` (honoring `nv.transform`, clipping, and top layers).
  [[nodiscard]] uint32_t hitTestNode(QPointF surfacePos) const;
  [[nodiscard]] std::optional<NodeSemantics> accessibilityInfoForNodeId(uint32_t nodeId) const;
  /// True while a native component plugin on `nodeId` has an active IME preedit composition.
  [[nodiscard]] bool isComposingNode(uint32_t nodeId) const noexcept;
  /// Redraws scheduled for a node's `QtPaintComponent` plugins.
  [[nodiscard]] uint64_t componentRedrawCountForNodeId(uint32_t nodeId) const;
  [[nodiscard]] size_t viewCount() const;
  [[nodiscard]] uint64_t reconcileUpdateCount() const noexcept;
  /// Geometry-only `move`s (nodes whose box alone changed: repositioned, nothing decoded).
  [[nodiscard]] uint64_t reconcileMoveCount() const noexcept;

  [[nodiscard]] QWidget* contentRootWidget() const noexcept;
  [[nodiscard]] bool hasOpenModalOverlay() const noexcept;
  [[nodiscard]] size_t topLayerCount() const noexcept;
  /// Content under the topmost modal is inert (a11y-hidden, Tab-skipped, input-blocked; never disabled).
  [[nodiscard]] bool isBackgroundInert() const noexcept;
  /// Color the `index`-th active scrim paints (`nullopt`: none, or a modal without `BACKDROP_SCRIM`).
  [[nodiscard]] std::optional<QColor> scrimColorAt(size_t index) const;

  [[nodiscard]] const NodeSemantics& semantics() const noexcept override;
  [[nodiscard]] QSize sizeHint() const override;

  class Impl;  // NvQtWidgetInternal.hpp

 protected:
  bool event(QEvent* event) override;
  void resizeEvent(QResizeEvent* event) override;
  void paintEvent(QPaintEvent* event) override;
  void keyPressEvent(QKeyEvent* event) override;
  bool focusNextPrevChild(bool next) override;

 private:
  void syncDevicePixelRatio();
  void syncDisplayCorners();
  void bindTopLevelWindow();
  QPointer<QWindow> bound_window_;
  QMetaObject::Connection window_state_conn_;
#if QT_VERSION < QT_VERSION_CHECK(6, 6, 0)
  QMetaObject::Connection screen_conn_;
#endif
  std::unique_ptr<Impl> impl_;
};

}  // namespace nv::qt
