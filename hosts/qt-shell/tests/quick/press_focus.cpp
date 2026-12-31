// Qt Quick `Interaction.keep_focus_on_press`: clicking a keep-focus button (a toolbar button)
// presses it but leaves the focused field focused; a plain focusable button, and the same button
// once the flag clears, take focus on click.
// Then the form of every native host: a press outside of a field ends the edit ([INV:press-focus-conformance]).
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#include <nv/host/testing/press_focus_scene.hpp>

#include <QElapsedTimer>
#include <QPointingDevice>
#include <QTest>

#include <set>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

void test_quick_keep_focus_on_press_click() {
  constexpr uint32_t kField = 2u, kKeeper = 3u, kLabel = 4u, kPlain = 5u;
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
    subscribe(w, button, {NV_INTERACTION_EVENT_PRESS, NV_INTERACTION_EVENT_FOCUS});
  }
  w.set_bool(kKeeper, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS, true);
  text_node(w, kLabel, "B");  // a click on the label walks up to the keeper first
  const uint32_t label[] = {kLabel};
  w.set_children(kKeeper, label);
  const uint32_t kids[] = {kField, kKeeper, kPlain};
  w.set_children(1u, kids);

  QuickHarness q(QSize(300, 200));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  spin();

  q.click(q.center(kField));
  NV_CHECK(item.focusedNodeId() == kField);
  q.click(q.center(kKeeper));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kKeeper) == 1u);
  NV_CHECK(item.focusedNodeId() == kField && app.count(NV_INTERACTION_EVENT_FOCUS, kKeeper) == 0u);
  q.click(q.center(kLabel));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kKeeper) == 2u && item.focusedNodeId() == kField);

  // Tab still reaches the keeper; a plain focusable button takes focus on click (the control case).
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kKeeper);
  q.click(q.center(kField));
  q.click(q.center(kPlain));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kPlain) == 1u && item.focusedNodeId() == kPlain);

  // Clearing the flag restores click focus.
  w.set_bool(kKeeper, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS, false);
  flush(item.host());
  q.click(q.center(kField));
  q.click(q.center(kKeeper));
  NV_CHECK(item.focusedNodeId() == kKeeper);
}

#if NV_MOD_TEXT_INPUT
using h::testing::PressFocusScene;

struct Form {
  static constexpr bool kFocusesReadOnly = true;
  ScriptedApp app;
  QuickHarness q{QSize(static_cast<int>(PressFocusScene::kWidth), static_cast<int>(PressFocusScene::kHeight))};
  QPointingDevice* screen = QTest::createTouchDevice();
  std::set<int> fingers;
  bool is_touch = false;
  uint64_t now_ms = 1'000u, down_ms = 0u;

  Form() {
    PressFocusScene::build(app.w);
    nv::host_modules::register_component_plugins(q.host());
    NV_CHECK(q.host().attach_interface(&ScriptedApp::get_interface));
    q.window.requestActivate();
    flush();
  }

  void flush() {
    ScriptedApp::flush(q.host());
    spin();
  }
  /// As people do it: with a click.
  void focus(uint32_t node) {
    q.click(q.center(node));
    spin();
    NV_CHECK(focused() == node);
  }
  [[nodiscard]] uint32_t focused() const { return q.item->focusedNodeId(); }
  [[nodiscard]] bool is_editing(uint32_t node) const { return q.item->focusedNodeId() == node; }
  [[nodiscard]] bool has_overlay() const {
    const auto at = PressFocusScene::box(PressFocusScene::kPopover);
    return q.item->hitTestNode(QPointF(at.mid_x(), at.mid_y())) == PressFocusScene::kPopover;
  }
  void press(float x, float y) {
    if (is_touch) {
      now_ms += 1'000u;
      touch(NV_INTERACTION_EVENT_POINTER_DOWN, 1u, x, y, now_ms);
      touch(NV_INTERACTION_EVENT_POINTER_UP, 1u, x, y, now_ms + 50u);
      return;
    }
    q.click(QPointF(x, y));
    spin();
  }
  /// Lets the window draw a frame. Qt Quick keeps the moves of a finger until then, and joins them.
  void draw() {
    bool is_drawn = false;
    const auto drawn = QObject::connect(&q.window, &QQuickWindow::frameSwapped, &q.window, [&] { is_drawn = true; });
    q.window.update();
    QElapsedTimer since;
    for (since.start(); !is_drawn && since.elapsed() < 5'000;) QCoreApplication::processEvents(QEventLoop::AllEvents, 10);
    QObject::disconnect(drawn);
    NV_CHECK(is_drawn);
  }
  /// As the window system reports it, with the time that passes on the way.
  void touch(NvInteractionEvent event, uint32_t id, float x, float y, uint64_t ms) {
    const auto finger = static_cast<int>(id);
    const QPoint at(static_cast<int>(x), static_cast<int>(y));
    const bool is_down = event == NV_INTERACTION_EVENT_POINTER_DOWN, is_up = event == NV_INTERACTION_EVENT_POINTER_UP;
    if (is_up) QTest::qWait(static_cast<int>(ms - down_ms));
    if (is_down) down_ms = ms;
    {
      auto touches = QTest::touchEvent(&q.window, screen);
      for (const int other : fingers) {
        if (other != finger) touches.stationary(other);
      }
      if (is_down) touches.press(finger, at, &q.window);
      else if (is_up) touches.release(finger, at, &q.window);
      else touches.move(finger, at, &q.window);
    }
    if (is_down) fingers.insert(finger);
    if (is_up) fingers.erase(finger);
    spin();
    if (event == NV_INTERACTION_EVENT_POINTER_MOVE) draw();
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

/// The buttons at the side of a mouse go back and forward. They press nothing.
void test_only_the_primary_button_ends_the_edit() {
  Form form;
  form.focus(PressFocusScene::kField);
  const auto empty = PressFocusScene::box(PressFocusScene::kEmpty);
  const QPointF at(empty.mid_x(), empty.mid_y());
  for (const Qt::MouseButton button : {Qt::RightButton, Qt::MiddleButton, Qt::BackButton, Qt::ForwardButton}) {
    form.q.mouse(QEvent::MouseButtonPress, at, button, button);
    form.q.mouse(QEvent::MouseButtonRelease, at, button, Qt::NoButton);
    NV_CHECK(form.is_editing(PressFocusScene::kField));
  }
}
#endif

}  // namespace

void nv_test_qt_quick_press_focus() {
  test_quick_keep_focus_on_press_click();
#if NV_MOD_TEXT_INPUT
  test_every_press_on_a_form();
  test_only_the_primary_button_ends_the_edit();
#endif
}
