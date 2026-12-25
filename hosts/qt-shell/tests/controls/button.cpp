// Qt Widgets `nv.button` native-view component runtime tests (`QPushButton`):
//   - real `QPushButton` mount, text / loading display, flat (`Ghost`) / default (`Submit`)
//   - `QPushButton::click()` dispatches `Press` once; `disabled` / `loading` blocks presses
//   - incremental sync on ancestor `Interaction.disabled` and dynamic `nv.button.label` (including
//     accessible name freshness)
//   - visual-child deferral strips label and chrome so child widgets render cleanly
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/button/nv_button_tables.generated.h>

#include <QCoreApplication>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPushButton>

namespace {

#if NV_MOD_BUTTON
using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

void test_qt_widget_button_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kBtn = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kBtn);
  size_node(w, kParent, 240.0f, 80.0f);
  size_node(w, kBtn, 120.0f, 38.0f);
  (void)w.set_str(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LABEL, "Confirm");
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_PRIMARY);
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_ROLE, NV_BUTTON_ROLE_SUBMIT);
  subscribe(w, kBtn, {NV_INTERACTION_EVENT_PRESS});
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kBtn};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* btn = qobject_cast<QPushButton*>(widget.nativeWidgetForNodeId(kBtn));
  NV_CHECK(btn != nullptr);
  NV_CHECK(btn->text() == QStringLiteral("Confirm"));
  NV_CHECK(btn->isEnabled());
  NV_CHECK(!btn->isFlat());
  NV_CHECK(btn->isDefault());

  const auto a11y_initial = widget.accessibilityInfoForNodeId(kBtn);
  NV_CHECK(a11y_initial.has_value() && a11y_initial->role == QAccessible::Button &&
           a11y_initial->label == QStringLiteral("Confirm"));

  // Click dispatches Press once.
  const size_t before_click = app.events.size();
  btn->click();
  size_t presses = 0u;
  for (size_t i = before_click; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kBtn && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_PRESS)) {
      ++presses;
    }
  }
  NV_CHECK(presses == 1u);

  // Label + Ghost variant update updates button text, flat state, and accessible label.
  (void)w.set_str(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LABEL, "Cancel");
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_VARIANT, NV_BUTTON_VARIANT_GHOST);
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_ROLE, NV_BUTTON_ROLE_BUTTON);
  flush(host);
  NV_CHECK(btn->text() == QStringLiteral("Cancel"));
  NV_CHECK(btn->isFlat());
  NV_CHECK(!btn->isDefault());
  const auto a11y_updated = widget.accessibilityInfoForNodeId(kBtn);
  NV_CHECK(a11y_updated.has_value() && a11y_updated->label == QStringLiteral("Cancel"));

  // Incremental ancestor `Interaction.disabled` propagates without mutating `nv.button`.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(!btn->isEnabled());
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(btn->isEnabled());

  // Loading disables button and shows an ellipsis instead of the label.
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LOADING, 1u);
  flush(host);
  NV_CHECK(!btn->isEnabled());
  NV_CHECK(btn->text() == QStringLiteral("\u2026"));
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LOADING, 0u);
  flush(host);

  // Visual child strips button label and sets transparent borderless stylesheet.
  text_node(w, kChild, "Badge");
  const uint32_t btn_kids[] = {kChild};
  w.set_children(kBtn, btn_kids);
  flush(host);
  auto* remounted = qobject_cast<QPushButton*>(widget.nativeWidgetForNodeId(kBtn));
  NV_CHECK(remounted != nullptr);
  NV_CHECK(remounted->text().isEmpty());
  NV_CHECK(remounted->isFlat());
  NV_CHECK(remounted->styleSheet().contains(QStringLiteral("padding: 0px")));
}

void test_qt_widget_pressable_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kPress = 3u;
  constexpr uint32_t kChild = 4u;
  constexpr uint32_t kTabPress = 5u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kPress);
  w.create(kTabPress);
  size_node(w, kParent, 280.0f, 120.0f);
  w.set(kParent, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);

  size_node(w, kPress, 140.0f, 40.0f);
  w.set(kPress, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(37, 99, 235));
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_ROLE, NV_BUTTON_ROLE_BUTTON);
  subscribe(w, kPress, {NV_INTERACTION_EVENT_PRESS});
  text_node(w, kChild, "Tap Here");
  const uint32_t press_kids[] = {kChild};
  w.set_children(kPress, press_kids);

  size_node(w, kTabPress, 100.0f, 32.0f);
  w.set(kTabPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_ROLE, NV_BUTTON_ROLE_BUTTON);
  w.set(kTabPress, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_TAB);
  (void)w.set_str(kTabPress, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Settings");
  subscribe(w, kTabPress, {NV_INTERACTION_EVENT_PRESS});

  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kPress, kTabPress};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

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

  QWidget* pw = widget.nativeWidgetForNodeId(kPress);
  NV_CHECK(pw != nullptr && qobject_cast<QPushButton*>(pw) == nullptr);
  NV_CHECK(pw->isEnabled());
  NV_CHECK(pw->focusPolicy() == Qt::StrongFocus);
  QWidget* cw = widget.nativeWidgetForNodeId(kChild);
  NV_CHECK(cw != nullptr && cw->parentWidget() == pw);

  const auto a11y_press = widget.accessibilityInfoForNodeId(kPress);
  NV_CHECK(a11y_press.has_value() && a11y_press->role == QAccessible::Button &&
           a11y_press->focusable && a11y_press->activatable && !a11y_press->disabled && !a11y_press->busy);
  const auto a11y_tab = widget.accessibilityInfoForNodeId(kTabPress);
  NV_CHECK(a11y_tab.has_value() && a11y_tab->role == QAccessible::PageTab &&
           a11y_tab->label == QStringLiteral("Settings"));

  // Pointer press + release dispatches Press once.
  size_t ev0 = app.events.size();
  QMouseEvent down(QEvent::MouseButtonPress, QPointF(20.0, 20.0), QPointF(20.0, 20.0), Qt::LeftButton,
                   Qt::LeftButton, Qt::NoModifier);
  QMouseEvent up(QEvent::MouseButtonRelease, QPointF(20.0, 20.0), QPointF(20.0, 20.0), Qt::LeftButton,
                 Qt::NoButton, Qt::NoModifier);
  QCoreApplication::sendEvent(pw, &down);
  QCoreApplication::sendEvent(pw, &up);
  NV_CHECK(count_presses(ev0, kPress) == 1u);

  // Keyboard Enter and Space activate focused pressable.
  ev0 = app.events.size();
  QKeyEvent enter_ev(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier);
  QKeyEvent space_ev(QEvent::KeyPress, Qt::Key_Space, Qt::NoModifier);
  QCoreApplication::sendEvent(pw, &enter_ev);
  QCoreApplication::sendEvent(pw, &space_ev);
  NV_CHECK(count_presses(ev0, kPress) == 2u);

  // Pressable.disabled (without Interaction.disabled) disables widget and blocks pointer & keys.
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_DISABLED, 1u);
  flush(host);
  NV_CHECK(!pw->isEnabled());
  NV_CHECK(pw->focusPolicy() == Qt::NoFocus);
  const auto a11y_dis = widget.accessibilityInfoForNodeId(kPress);
  NV_CHECK(a11y_dis.has_value() && a11y_dis->disabled && !a11y_dis->focusable && !a11y_dis->busy);
  ev0 = app.events.size();
  QCoreApplication::sendEvent(pw, &down);
  QCoreApplication::sendEvent(pw, &up);
  QCoreApplication::sendEvent(pw, &enter_ev);
  QCoreApplication::sendEvent(pw, &space_ev);
  NV_CHECK(count_presses(ev0, kPress) == 0u);

  // Loading sets busy + disabled and blocks presses; clearing re-enables.
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_DISABLED, 0u);
  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_LOADING, 1u);
  flush(host);
  const auto a11y_load = widget.accessibilityInfoForNodeId(kPress);
  NV_CHECK(a11y_load.has_value() && a11y_load->disabled && a11y_load->busy);
  NV_CHECK(!pw->isEnabled());
  ev0 = app.events.size();
  QCoreApplication::sendEvent(pw, &enter_ev);
  NV_CHECK(count_presses(ev0, kPress) == 0u);

  w.set(kPress, NV_TABLE_PRESSABLE_DESC, NV_TABLE_PRESSABLE_LOADING, 0u);
  flush(host);
  NV_CHECK(pw->isEnabled());

  // Ancestor Interaction.disabled propagates without mutating nv.pressable.
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(!pw->isEnabled());
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(pw->isEnabled());
}
#endif

}  // namespace

void nv_test_qt_button() {
#if NV_MOD_BUTTON
  test_qt_widget_button_behavior();
  test_qt_widget_pressable_behavior();
#endif
}
