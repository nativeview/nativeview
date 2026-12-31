// Qt Widgets `Interaction.keep_focus_on_press`: clicking a keep-focus button (a toolbar button)
// presses it but leaves the focused `QLineEdit` editing (its frame takes Tab focus, never click
// focus); a plain focusable button, and the same button once the flag clears, take focus on click.
// Then the form of every native host: a press outside of a field ends the edit ([INV:press-focus-conformance]).
#include <nv/qt/widget.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/host/testing/press_focus_scene.hpp>

#include <QLineEdit>
#include <QPointingDevice>
#include <QTouchEvent>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

void test_keep_focus_on_press_click() {
  constexpr uint32_t kField = 2u, kKeeper = 3u, kPlain = 4u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kField);
  size_node(w, kField, 200.0f, 24.0f);
  w.set_bool(kField, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set_bool(kField, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
#if NV_MOD_TEXT_INPUT
  (void)w.set_str(kField, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "draft");
#endif
  for (const uint32_t button : {kKeeper, kPlain}) {
    w.create(button);
    size_node(w, button, 80.0f, 30.0f);
    w.set_bool(button, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
    subscribe(w, button, {NV_INTERACTION_EVENT_PRESS});
  }
  w.set_bool(kKeeper, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS, true);
  const uint32_t kids[] = {kField, kKeeper, kPlain};
  w.set_children(1u, kids);

  NvQtWidget widget(QtHostConfig{.width = 300.0f, .height = 200.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();
  widget.activateWindow();
  spin();
  QWidget* field = widget.nativeWidgetForNodeId(kField);
  QWidget* keeper = widget.nativeWidgetForNodeId(kKeeper);
  QWidget* plain = widget.nativeWidgetForNodeId(kPlain);
  NV_CHECK(field != nullptr && keeper != nullptr && plain != nullptr);
  if (field == nullptr || keeper == nullptr || plain == nullptr) return;
#if NV_MOD_TEXT_INPUT
  NV_CHECK(dynamic_cast<QLineEdit*>(field) != nullptr);
#endif
  NV_CHECK(keeper->focusPolicy() == Qt::TabFocus && plain->focusPolicy() == Qt::StrongFocus);
  const QPointF mid(40.0, 15.0);

  field->setFocus(Qt::OtherFocusReason);
  spin();
  NV_CHECK(field->hasFocus());
  click(keeper, mid);
  spin();
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kKeeper) == 1u);
  NV_CHECK(field->hasFocus() && !keeper->hasFocus());

  // A plain focusable button takes focus on click (the control case).
  click(plain, mid);
  spin();
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kPlain) == 1u && plain->hasFocus() && !field->hasFocus());

  // Clearing the flag restores click focus.
  w.set_bool(kKeeper, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS, false);
  flush(host);
  NV_CHECK(keeper->focusPolicy() == Qt::StrongFocus);
  field->setFocus(Qt::OtherFocusReason);
  spin();
  click(keeper, mid);
  spin();
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kKeeper) == 2u && keeper->hasFocus() && !field->hasFocus());
  widget.hide();
}

#if NV_MOD_TEXT_INPUT
using h::testing::PressFocusScene;

struct Form {
  static constexpr bool kFocusesReadOnly = true;
  ScriptedApp app;
  NvQtWidget widget{QtHostConfig{.width = PressFocusScene::kWidth, .height = PressFocusScene::kHeight}};
  QPointingDevice screen{"touch", 1, QInputDevice::DeviceType::TouchScreen, QPointingDevice::PointerType::Finger,
                         QInputDevice::Capability::Position, 4, 0};
  bool is_touch = false;
  uint64_t now_ms = 1'000u;

  Form() {
    PressFocusScene::build(app.w);
    nv::host_modules::register_component_plugins(widget.host());
    NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
    widget.resize(static_cast<int>(PressFocusScene::kWidth), static_cast<int>(PressFocusScene::kHeight));
    widget.show();
    widget.activateWindow();
    flush();
  }
  ~Form() { widget.hide(); }

  void flush() {
    ScriptedApp::flush(widget.host());
    spin();
  }
  void focus(uint32_t node) {
    widget.nativeWidgetForNodeId(node)->setFocus(Qt::OtherFocusReason);
    spin();
    NV_CHECK(focused() == node);
  }
  [[nodiscard]] uint32_t focused() const {
    const QWidget* keys = widget.focusWidget();
    for (uint32_t node = PressFocusScene::kField; keys != nullptr && node <= PressFocusScene::kEmpty; ++node) {
      const QWidget* w = widget.nativeWidgetForNodeId(node);
      if (w != nullptr && (w == keys || w->isAncestorOf(keys))) return node;
    }
    return 0u;
  }
  [[nodiscard]] bool is_editing(uint32_t node) const {
    const auto* field = qobject_cast<QLineEdit*>(widget.nativeWidgetForNodeId(node));
    return field != nullptr && field->hasFocus();
  }
  [[nodiscard]] bool has_overlay() const { return widget.topLayerCount() > 0u; }
  void press(float x, float y) {
    if (is_touch) {
      now_ms += 1'000u;
      touch(NV_INTERACTION_EVENT_POINTER_DOWN, 1u, x, y, now_ms);
      touch(NV_INTERACTION_EVENT_POINTER_UP, 1u, x, y, now_ms + 50u);
      return;
    }
    const QPoint at(static_cast<int>(x), static_cast<int>(y));
    QWidget* under = widget.childAt(at);
    if (under == nullptr) under = &widget;
    click(under, under->mapFrom(&widget, at));
    spin();
  }
  void touch(NvInteractionEvent event, uint32_t id, float x, float y, uint64_t ms) {
    const QPointF at(x, y);
    const bool is_down = event == NV_INTERACTION_EVENT_POINTER_DOWN, is_up = event == NV_INTERACTION_EVENT_POINTER_UP;
    QList<QEventPoint> points{QEventPoint(static_cast<int>(id), is_down ? QEventPoint::Pressed : is_up ? QEventPoint::Released : QEventPoint::Updated,
                                          at, widget.mapToGlobal(at))};
    QTouchEvent e(is_down ? QEvent::TouchBegin : is_up ? QEvent::TouchEnd : QEvent::TouchUpdate, &screen, Qt::NoModifier, points);
    e.setTimestamp(ms);
    QApplication::sendEvent(&widget, &e);
    spin();
  }
};

void expect(bool is_true, const std::string& what) {
  if (!is_true) std::cerr << "press focus: " << what << "\n";
  NV_CHECK(is_true);
}

void test_every_press_on_a_form() {
  for (const bool is_touch : {false, true}) {
    Form form;
    form.is_touch = is_touch;
    PressFocusScene::check(form.app, form, expect);
    PressFocusScene::check_touch(form, expect);
    PressFocusScene::check_popover(form.app, form, expect);
    PressFocusScene::check_removal(form.app, form, expect);
  }
}

/// The focus of the app around the surface is not ours.
void test_a_field_outside_of_the_surface_keeps_its_focus() {
  QWidget window;
  window.resize(320, 520);
  QLineEdit outside(&window);
  outside.setGeometry(0, 480, 320, 30);
  ScriptedApp app;
  PressFocusScene::build(app.w);
  NvQtWidget widget(QtHostConfig{.width = PressFocusScene::kWidth, .height = PressFocusScene::kHeight}, &window);
  widget.setGeometry(0, 0, static_cast<int>(PressFocusScene::kWidth), static_cast<int>(PressFocusScene::kHeight));
  nv::host_modules::register_component_plugins(widget.host());
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  window.show();
  window.activateWindow();
  spin();
  outside.setFocus(Qt::OtherFocusReason);
  spin();
  NV_CHECK(outside.hasFocus());
  const auto empty = PressFocusScene::box(PressFocusScene::kEmpty);
  const QPoint at(static_cast<int>(empty.mid_x()), static_cast<int>(empty.mid_y()));
  QWidget* under = widget.childAt(at);
  click(under != nullptr ? under : &widget, under != nullptr ? under->mapFrom(&widget, at) : at);
  spin();
  NV_CHECK(outside.hasFocus());
  window.hide();
}
#endif

}  // namespace

void nv_test_qt_press_focus() {
  test_keep_focus_on_press_click();
#if NV_MOD_TEXT_INPUT
  test_every_press_on_a_form();
  test_a_field_outside_of_the_surface_keeps_its_focus();
#endif
}
