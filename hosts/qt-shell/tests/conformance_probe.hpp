#pragma once

#include "helpers.hpp"

#include <nv/qt/semantics.hpp>
#include <nv/qt/widget.hpp>

#include <QAccessible>
#include <QKeyEvent>
#include <QScrollArea>
#include <QScrollBar>

#include <functional>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::qt::test {

/// The Qt key and text of a W3C `KeyboardEvent.key` value.
inline std::pair<Qt::Key, QString> conformance_qt_key(std::string_view key) {
  if (key.size() == 1u) {
    const QChar ch = QChar::fromLatin1(key[0]);
    return {static_cast<Qt::Key>(ch.toUpper().unicode()), QString(ch)};
  }
  if (key == "Enter") return {Qt::Key_Return, QStringLiteral("\r")};
  if (key == "Escape") return {Qt::Key_Escape, {}};
  if (key == "Tab") return {Qt::Key_Tab, QStringLiteral("\t")};
  if (key == "ArrowUp") return {Qt::Key_Up, {}};
  if (key == "ArrowDown") return {Qt::Key_Down, {}};
  if (key == "ArrowLeft") return {Qt::Key_Left, {}};
  if (key == "ArrowRight") return {Qt::Key_Right, {}};
  NV_CHECK(!"key outside the conformance key set");
  return {Qt::Key_unknown, {}};
}

template <class Suite>
class QtConformanceProbe final : public Suite::Probe {
 public:
  using SetupFn = std::function<void(QtHost&)>;

  explicit QtConformanceProbe(const typename Suite::Case& c, SetupFn setup = {})
      : widget_(std::make_unique<NvQtWidget>(QtHostConfig{.surface_id = 1u, .width = c.width, .height = c.height})) {
    widget_->resize(static_cast<int>(c.width), static_cast<int>(c.height));
    if (setup) setup(widget_->host());
  }

  ~QtConformanceProbe() override {
    widget_.reset();
    spin();
  }

  void deliver(std::span<const uint8_t> frame) override {
    app_.serve(frame);
    if (!attached_) {
      NV_CHECK(widget_->host().attach_interface(&ScriptedApp::get_interface));
      widget_->show();
      attached_ = true;
    } else {
      flush(widget_->host());
    }
    spin();
  }

  std::optional<typename Suite::Rect> frame(uint32_t node) override {
    QWidget* w = widget_->nativeWidgetForNodeId(node);
    if (w == nullptr || w == widget_.get() || !w->isVisibleTo(widget_.get())) return std::nullopt;
    const QPoint at = w->mapTo(widget_.get(), QPoint(0, 0));
    return typename Suite::Rect{float(at.x()), float(at.y()), float(w->width()), float(w->height())};
  }

  uint32_t hit(float x, float y) override { return node_at(widget_->childAt(QPoint(int(x), int(y)))); }

  // Real mouse events at the deepest widget under the point; unaccepted events propagate to
  // the parents as on screen.
  void click(float x, float y) override {
    QWidget* target = widget_->childAt(QPoint(int(x), int(y)));
    if (target == nullptr) target = widget_.get();
    nv::qt::test::click(target, target->mapFrom(widget_.get(), QPointF(x, y)));
    spin();
  }

  void key(uint32_t node, std::string_view key) override {
    QWidget* w = widget_->nativeWidgetForNodeId(node);
    NV_CHECK(w != nullptr);
    w->setFocus(Qt::OtherFocusReason);
    const auto [code, text] = conformance_qt_key(key);
    QKeyEvent down(QEvent::KeyPress, code, Qt::NoModifier, text);
    QKeyEvent up(QEvent::KeyRelease, code, Qt::NoModifier, text);
    QApplication::sendEvent(w, &down);
    QApplication::sendEvent(w, &up);
    spin();
  }

  std::vector<typename Suite::Event> take_events() override {
    return app_.take_interaction_events<typename Suite::Event>();
  }

  // What assistive technology reads: the widget's `QAccessibleInterface`.
  std::optional<typename Suite::A11y> a11y(uint32_t node) override {
    QWidget* w = widget_->nativeWidgetForNodeId(node);
    if (w == nullptr || !w->isVisibleTo(widget_.get())) return std::nullopt;
    QAccessibleInterface* iface = QAccessible::queryAccessibleInterface(w);
    if (iface == nullptr || iface->state().invisible) return std::nullopt;
    const std::string label = iface->text(QAccessible::Name).toStdString();
    const QAccessible::Role role = iface->role();
    const QAccessible::State st = iface->state();
    std::optional<uint8_t> checked;
    if (st.checkable) {
      checked = st.checkStateMixed ? NV_ARIA_TRI_STATE_MIXED
                                   : st.checked ? NV_ARIA_TRI_STATE_TRUE : NV_ARIA_TRI_STATE_FALSE;
    }
    std::optional<float> value_now;
    if (auto* vi = iface->valueInterface()) {
      const QVariant cur = vi->currentValue();
      if (cur.isValid() && !cur.isNull()) value_now = cur.toFloat();
    }
    return typename Suite::A11y{aria_role_of(role).value_or(0xFFu), label, checked, value_now};
  }

  // Before 6.11 Qt has no `Switch`, and never a search box: they are a check box and a text field.
  uint8_t shown_role(uint8_t role) override { return aria_role_of(qt_role(role)).value_or(role); }

  std::optional<uint32_t> pixel(float x, float y) override {
    const QColor c = nv::qt::test::pixel(render(widget_.get()), int(x), int(y));
    return uint32_t(c.red()) << 24u | uint32_t(c.green()) << 16u | uint32_t(c.blue()) << 8u | uint32_t(c.alpha());
  }

  void focus(uint32_t node) override {
    QWidget* w = widget_->nativeWidgetForNodeId(node);
    NV_CHECK(w != nullptr);
    w->setFocus(Qt::OtherFocusReason);
    spin();
  }

  uint32_t focused() override { return node_at(widget_->focusWidget()); }

  std::vector<uint32_t> take_close_events() override { return app_.take_close_events(); }

  void scroll(uint32_t node, float dx, float dy) override {
    QWidget* w = widget_->nativeWidgetForNodeId(node);
    if (w == nullptr) return;
    auto* area = qobject_cast<QScrollArea*>(w);
    if (area == nullptr) area = w->findChild<QScrollArea*>(QString(), Qt::FindDirectChildrenOnly);
    if (area == nullptr) return;
    if (QScrollBar* h = area->horizontalScrollBar()) h->setValue(h->value() + static_cast<int>(dx));
    if (QScrollBar* v = area->verticalScrollBar()) v->setValue(v->value() + static_cast<int>(dy));
    spin();
  }

  std::optional<std::pair<float, float>> scroll_offset(uint32_t node) override {
    QWidget* w = widget_->nativeWidgetForNodeId(node);
    if (w == nullptr) return std::nullopt;
    auto* area = qobject_cast<QScrollArea*>(w);
    if (area == nullptr) area = w->findChild<QScrollArea*>(QString(), Qt::FindDirectChildrenOnly);
    if (area == nullptr) return std::nullopt;
    const float sx = area->horizontalScrollBar() ? float(area->horizontalScrollBar()->value()) : 0.0f;
    const float sy = area->verticalScrollBar() ? float(area->verticalScrollBar()->value()) : 0.0f;
    return std::pair<float, float>{sx, sy};
  }

 private:
  // The first ARIA role Qt shows as `role`.
  static std::optional<uint8_t> aria_role_of(QAccessible::Role role) {
    for (uint32_t aria = 0u; aria < 256u && role != QAccessible::Grouping; ++aria) {
      if (qt_role(static_cast<uint8_t>(aria)) == role) return static_cast<uint8_t>(aria);
    }
    return std::nullopt;
  }

  uint32_t node_at(const QWidget* w) const {
    for (; w != nullptr && w != widget_.get(); w = w->parentWidget()) {
      if (const uint32_t id = widget_->nodeIdForNativeWidget(w); id != 0u) return id;
    }
    return 0u;
  }

  ScriptedApp app_;  // outlives the host's runtime surface
  std::unique_ptr<NvQtWidget> widget_;
  bool attached_ = false;
};

}  // namespace nv::qt::test
