// Qt Quick `nv.pressable` native-view component runtime tests (`NvQtQuickPressableItem`):
//   - unstyled pressable preserves full scene-graph `Visual` painting + child rendering
//   - default `QAccessible::Button` role vs explicit ARIA role preservation + `busy` when loading
//   - focus + keyboard `Enter`/`Space` + pointer click activation when enabled
//   - `Pressable.disabled`, `Pressable.loading`, and ancestor `Interaction.disabled` block input
#include <nv/qt/quick_internal.hpp>
#include "quick_helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/button/nv_button_tables.generated.h>

#include <QKeyEvent>
#include <QQuickItem>

namespace {

#if NV_MOD_BUTTON
using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

void test_quick_pressable_semantics_input_and_disabled() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kPress = 3u;
  constexpr uint32_t kChild = 4u;
  constexpr uint32_t kTabPress = 5u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  w.create(kParent);
  size_node(w, kParent, 240.0f, 120.0f);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);

  w.create(kPress);
  size_node(w, kPress, 140.0f, 40.0f);
  w.set(kPress, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(37, 99, 235));
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_ROLE, NV_BUTTON_ROLE_SUBMIT);
  w.set_events(kPress, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               h::event_set_bit(NV_INTERACTION_EVENT_PRESS));
  w.create(kChild);
  size_node(w, kChild, 60.0f, 20.0f);
  w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(34, 197, 94));
  const uint32_t press_kids[] = {kChild};
  w.set_children(kPress, press_kids);

  w.create(kTabPress);
  size_node(w, kTabPress, 100.0f, 32.0f);
  w.set(kTabPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_ROLE, NV_BUTTON_ROLE_BUTTON);
  w.set(kTabPress, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_TAB);
  (void)w.set_str(kTabPress, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Home");
  w.set_events(kTabPress, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               h::event_set_bit(NV_INTERACTION_EVENT_PRESS));

  const uint32_t par_kids[] = {kPress, kTabPress};
  w.set_children(kParent, par_kids);
  const uint32_t root_kids[] = {kParent};
  w.set_children(1u, root_kids);

  QuickHarness q(QSize(240, 120));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();

  auto count_presses = [&](size_t from, uint32_t node_id) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == node_id && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PRESS)) {
        ++n;
      }
    }
    return n;
  };

  // Unstyled pressable renders both its own blue Visual background and its green child.
  const QColor child_px = img.pixelColor(20, 10);
  const QColor bg_px = img.pixelColor(100, 20);
  NV_CHECK(child_px.green() > 160 && child_px.red() < 80);
  NV_CHECK(bg_px.blue() > 180 && bg_px.red() < 80);

  // Default Button role when explicit ARIA role is unset; explicit Tab role preserved.
  const auto a11y_press = item.accessibilityInfoForNodeId(kPress);
  NV_CHECK(a11y_press.has_value() && a11y_press->role == QAccessible::Button &&
           a11y_press->focusable && a11y_press->activatable && !a11y_press->disabled && !a11y_press->busy);
  const auto a11y_tab = item.accessibilityInfoForNodeId(kTabPress);
  NV_CHECK(a11y_tab.has_value() && a11y_tab->role == QAccessible::PageTab &&
           a11y_tab->label == QStringLiteral("Home"));

  // Pointer click dispatches Press once.
  size_t ev0 = app.events.size();
  (void)item.impl()->pointer(NV_INTERACTION_EVENT_POINTER_DOWN, QPointF(100.0, 20.0), 1u,
                                          NV_POINTER_TYPE_MOUSE, 0u, 1u, 1000u);
  (void)item.impl()->pointer(NV_INTERACTION_EVENT_POINTER_UP, QPointF(100.0, 20.0), 1u,
                                          NV_POINTER_TYPE_MOUSE, 0u, 0u, 2000u);
  NV_CHECK(count_presses(ev0, kPress) == 1u);

  // Focus + Enter and Space keyboard activation.
  item.impl()->set_focus(kPress);
  ev0 = app.events.size();
  QKeyEvent enter_ev(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier);
  QKeyEvent space_ev(QEvent::KeyPress, Qt::Key_Space, Qt::NoModifier);
  (void)item.impl()->key(enter_ev);
  (void)item.impl()->key(space_ev);
  NV_CHECK(count_presses(ev0, kPress) == 2u);

  // Pressable.disabled (without Interaction.disabled) blocks pointer and keyboard activation.
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_DISABLED, 1u);
  flush(item.host());
  const auto a11y_dis = item.accessibilityInfoForNodeId(kPress);
  NV_CHECK(a11y_dis.has_value() && a11y_dis->disabled && !a11y_dis->focusable && !a11y_dis->busy);
  ev0 = app.events.size();
  (void)item.impl()->pointer(NV_INTERACTION_EVENT_POINTER_DOWN, QPointF(100.0, 20.0), 1u,
                                          NV_POINTER_TYPE_MOUSE, 0u, 1u, 3000u);
  (void)item.impl()->pointer(NV_INTERACTION_EVENT_POINTER_UP, QPointF(100.0, 20.0), 1u,
                                          NV_POINTER_TYPE_MOUSE, 0u, 0u, 4000u);
  (void)item.impl()->key(enter_ev);
  (void)item.impl()->key(space_ev);
  NV_CHECK(count_presses(ev0, kPress) == 0u);

  // Loading sets busy + disabled and blocks presses; ancestor Interaction.disabled propagates.
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_DISABLED, 0u);
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_LOADING, 1u);
  flush(item.host());
  const auto a11y_load = item.accessibilityInfoForNodeId(kPress);
  NV_CHECK(a11y_load.has_value() && a11y_load->disabled && a11y_load->busy);
  ev0 = app.events.size();
  (void)item.impl()->key(enter_ev);
  NV_CHECK(count_presses(ev0, kPress) == 0u);

  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_LOADING, 0u);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(item.host());
  NV_CHECK(item.accessibilityInfoForNodeId(kPress)->disabled);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(item.host());
  NV_CHECK(!item.accessibilityInfoForNodeId(kPress)->disabled);
}
#endif

}  // namespace

void nv_test_qt_quick_button() {
#if NV_MOD_BUTTON
  test_quick_pressable_semantics_input_and_disabled();
#endif
}
