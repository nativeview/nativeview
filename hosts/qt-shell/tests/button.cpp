// Qt Widgets `nv.button` native-view component runtime tests (`QPushButton`):
//   - real `QPushButton` mount, text / loading display, flat (`Ghost`) / default (`Submit`)
//   - `QPushButton::click()` dispatches `Press` once; `disabled` / `loading` blocks presses
//   - incremental sync on ancestor `Interaction.disabled` and dynamic `nv.button.label` (including
//     accessible name freshness)
//   - visual-child deferral strips label and chrome so child widgets render cleanly
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#include <nv/button/nv_button_tables.generated.h>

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

  // Loading disables button and displays loading ellipsis.
  w.set(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LOADING, 1u);
  flush(host);
  NV_CHECK(!btn->isEnabled());
  NV_CHECK(btn->text() == QStringLiteral("Cancel..."));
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
#endif

}  // namespace

void nv_test_qt_button() {
#if NV_MOD_BUTTON
  test_qt_widget_button_behavior();
#endif
}
