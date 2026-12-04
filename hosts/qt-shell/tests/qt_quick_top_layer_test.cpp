// Qt Quick top-layer contract over the shared `host::testing::TopLayerScene`: portal out of a
// clipped parent painted unclipped, scrim painted in the item's color, modal inertness (content
// unpickable, a11y-invisible, Tab trapped; never disabled), focus into the modal and back to the
// opener, keep-alive close / reopen, Escape forwarded as a plain key (consumed iff an overlay
// closes; never a host close), pointer-down light dismiss (modal swallows, popover lets the press
// through, anchor excluded), and mounted overlays exposed under the accessible root.
#include "nve_host_modules.generated.h"
#include "qt_quick_helpers.hpp"

#include <nve/host/testing/top_layer_scene.hpp>

#include <cstdio>

#include <QAccessible>

namespace {

using namespace nve::qt;
using namespace nve::qt::test;
namespace h = nve::host;
using S = h::testing::TopLayerScene;

size_t key_downs(const ScriptedApp& app, std::string_view key) {
  size_t n = 0u;
  for (const auto& e : app.events) {
    n += e.ev.table == NVE_TABLE_INTERACTION && e.ev.event == NVE_INTERACTION_EVENT_KEY_DOWN && e.key() == key;
  }
  return n;
}

QAccessibleInterface* a11y_find(QAccessibleInterface* at, const QString& name) {
  if (at == nullptr) return nullptr;
  if (at->text(QAccessible::Name) == name) return at;
  for (int i = 0; i < at->childCount(); ++i) {
    if (QAccessibleInterface* hit = a11y_find(at->child(i), name)) return hit;
  }
  return nullptr;
}

// Hidden from assistive technology: the node or one of its ancestors is `invisible`.
bool a11y_hidden(QAccessibleInterface* at) {
  for (; at != nullptr; at = at->parent()) {
    if (at->state().invisible) return true;
  }
  return false;
}

void test_quick_top_layer_contract() {
  ScriptedApp app;
  S::mount(app.w);
  app.w.set(S::kTrigger, NVE_TABLE_ACCESSIBILITY_DESC, NVE_TABLE_ACCESSIBILITY_ROLE, NVE_ARIA_ROLE_BUTTON);
  (void)app.w.set_str(S::kTrigger, NVE_TABLE_ACCESSIBILITY_DESC, NVE_TABLE_ACCESSIBILITY_LABEL, "Open");
  app.w.set(S::kModalBtn, NVE_TABLE_ACCESSIBILITY_DESC, NVE_TABLE_ACCESSIBILITY_ROLE, NVE_ARIA_ROLE_BUTTON);
  (void)app.w.set_str(S::kModalBtn, NVE_TABLE_ACCESSIBILITY_DESC, NVE_TABLE_ACCESSIBILITY_LABEL, "Confirm");
  QuickHarness q(QSize(640, 420));
  ProbeItem& item = *q.item;
  nve::host_modules::register_component_plugins(item.host());
  NVE_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  item.forceActiveFocus();
  spin();
  NVE_CHECK(item.nodeRect(S::kModal).isEmpty());
  q.click(QPointF(10.0, 10.0));  // focus the trigger: the modal's opener
  NVE_CHECK(item.focusedNodeId() == S::kTrigger);

  // Open: portal outside the clip, item-colored scrim, inert content, focus inside.
  S::set_modal(app.w, S::kModalOpen);
  flush(item.host());
  spin();
  const QRectF mrect = item.nodeRect(S::kModal);
  NVE_CHECK(mrect.x() > 100.0 && mrect.y() > 60.0);
  NVE_CHECK(item.hitTestNode(item.nodeRect(S::kModalBtn).center(), false) == S::kModalBtn);
  NVE_CHECK(item.hitTestNode(QPointF(10.0, 10.0), false) == 0u);  // the trigger is under the barrier
  const QColor backdrop = q.grab().pixelColor(630, 410);
  NVE_CHECK(backdrop.blue() > backdrop.red() + 60 && backdrop.blue() > backdrop.green() + 60);  // rgba(0,0,255,128)
  NVE_CHECK(item.focusedNodeId() == S::kModalBtn);
  q.key(Qt::Key_Tab);
  NVE_CHECK(item.focusedNodeId() == S::kField);
  q.key(Qt::Key_Tab);
  NVE_CHECK(item.focusedNodeId() == S::kModalBtn);
  QAccessibleInterface* root = QAccessible::queryAccessibleInterface(&item);
  QAccessibleInterface* opener = a11y_find(root, QStringLiteral("Open"));
  QAccessibleInterface* confirm = a11y_find(root, QStringLiteral("Confirm"));
  NVE_CHECK(opener != nullptr && opener->state().invisible && !opener->state().disabled);
  NVE_CHECK(confirm != nullptr && !confirm->state().invisible && confirm->parent() != nullptr);

  // Escape: a plain key, swallowed by a non-escapable modal; one runtime close with CLOSE_ON_ESCAPE.
  app.events.clear();
  q.key(Qt::Key_Escape);
  NVE_CHECK(key_downs(app, "Escape") == 1u && app.close_count() == 0u);
  S::set_modal(app.w, S::kModalOpen | NVE_OVERLAY_FLAGS_CLOSE_ON_ESCAPE);
  flush(item.host());
  app.events.clear();
  q.key(Qt::Key_Escape);
  NVE_CHECK(key_downs(app, "Escape") == 1u && app.close_count(S::kModal) == 1u && app.close_count() == 1u);

  // Backdrop press: light dismiss, swallowed.
  app.events.clear();
  q.click(QPointF(630.0, 410.0));
  NVE_CHECK(app.close_count(S::kModal) == 1u && app.count(NVE_INTERACTION_EVENT_PRESS) == 0u);

  // Close: kept alive (nested in its parent, hidden and out of the accessibility tree), content
  // live again, focus back to the opener; reopen reuses it.
  S::set_modal(app.w, 0u);
  flush(item.host());
  spin();
  NVE_CHECK(item.focusedNodeId() == S::kTrigger && item.hitTestNode(QPointF(10.0, 10.0), false) == S::kTrigger);
  NVE_CHECK(!a11y_find(root, QStringLiteral("Open"))->state().invisible);
  NVE_CHECK(a11y_hidden(a11y_find(root, QStringLiteral("Confirm"))));
  S::set_modal(app.w, S::kModalOpen);
  flush(item.host());
  NVE_CHECK(item.hitTestNode(item.nodeRect(S::kModalBtn).center(), false) == S::kModalBtn);
  S::set_modal(app.w, 0u);
  flush(item.host());

  // Popover: a press on its anchor keeps it, one elsewhere closes it and still presses below.
  S::set_popover(app.w, NVE_OVERLAY_FLAGS_OPEN | NVE_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(item.host());
  app.events.clear();
  q.click(QPointF(10.0, 10.0));
  NVE_CHECK(app.close_count() == 0u && app.count(NVE_INTERACTION_EVENT_PRESS, S::kTrigger) == 1u);
  q.click(QPointF(95.0, 55.0));
  NVE_CHECK(app.close_count(S::kPopover) == 1u);
}

void test_quick_modal_focus_contract() {
  ScriptedApp app;
  S::mount(app.w);
  S::mount_nested(app.w);
  QuickHarness q(QSize(640, 420));
  ProbeItem& item = *q.item;
  nve::host_modules::register_component_plugins(item.host());
  NVE_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  item.forceActiveFocus();
  spin();
  const char* failed = S::modal_focus_contract(
      app.w, [&] { flush(item.host()); }, [&] { return item.focusedNodeId(); },
      [&](uint32_t node) { q.click(item.nodeRect(node).center()); });  // a click focuses
  if (failed != nullptr) std::fprintf(stderr, "qt quick modal focus contract: %s\n", failed);
  NVE_CHECK(failed == nullptr);
}

}  // namespace

void nve_test_qt_quick_top_layer() {
  test_quick_top_layer_contract();
  test_quick_modal_focus_contract();
}
