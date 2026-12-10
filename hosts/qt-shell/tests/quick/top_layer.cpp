// Qt Quick top-layer contract over the shared `host::testing::TopLayerScene`: portal out of a
// clipped parent painted unclipped, scrim painted in the item's color, modal inertness (content
// unpickable, a11y-invisible, Tab trapped; never disabled), focus into the modal and back to the
// opener, keep-alive close / reopen, Escape forwarded as a plain key (consumed iff an overlay
// closes; never a host close), pointer-down light dismiss (modal swallows, popover lets the press
// through, anchor excluded), and mounted overlays exposed under the accessible root.
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#include <nv/host/testing/top_layer_scene.hpp>

#include <cstdio>

#include <QAccessible>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
using S = h::testing::TopLayerScene;

size_t key_downs(const ScriptedApp& app, std::string_view key) {
  size_t n = 0u;
  for (const auto& e : app.events) {
    n += e.ev.table == NV_TABLE_INTERACTION && e.ev.event == NV_INTERACTION_EVENT_KEY_DOWN && e.key() == key;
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
  app.w.set(S::kTrigger, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_BUTTON);
  (void)app.w.set_str(S::kTrigger, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Open");
  app.w.set(S::kModalBtn, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_BUTTON);
  (void)app.w.set_str(S::kModalBtn, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Confirm");
  QuickHarness q(QSize(640, 420));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  item.forceActiveFocus();
  spin();
  NV_CHECK(item.nodeRect(S::kModal).isEmpty());
  q.click(QPointF(10.0, 10.0));  // focus the trigger: the modal's opener
  NV_CHECK(item.focusedNodeId() == S::kTrigger);

  // Open: portal outside the clip, item-colored scrim, inert content, focus inside.
  S::set_modal(app.w, S::kModalOpen);
  flush(item.host());
  spin();
  const QRectF mrect = item.nodeRect(S::kModal);
  NV_CHECK(mrect.x() > 100.0 && mrect.y() > 60.0);
  NV_CHECK(item.hitTestNode(item.nodeRect(S::kModalBtn).center(), false) == S::kModalBtn);
  NV_CHECK(item.hitTestNode(QPointF(10.0, 10.0), false) == 0u);  // the trigger is under the barrier
  const QColor backdrop = q.grab().pixelColor(630, 410);
  NV_CHECK(backdrop.blue() > backdrop.red() + 60 && backdrop.blue() > backdrop.green() + 60);  // rgba(0,0,255,128)
  NV_CHECK(item.focusedNodeId() == S::kModalBtn);
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == S::kField);
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == S::kModalBtn);
  QAccessibleInterface* root = QAccessible::queryAccessibleInterface(&item);
  QAccessibleInterface* opener = a11y_find(root, QStringLiteral("Open"));
  QAccessibleInterface* confirm = a11y_find(root, QStringLiteral("Confirm"));
  NV_CHECK(opener != nullptr && opener->state().invisible && !opener->state().disabled);
  NV_CHECK(confirm != nullptr && !confirm->state().invisible && confirm->parent() != nullptr);

  // Escape: a plain key, swallowed by a non-escapable modal; one runtime close with CLOSE_ON_ESCAPE.
  app.events.clear();
  q.key(Qt::Key_Escape);
  NV_CHECK(key_downs(app, "Escape") == 1u && app.close_count() == 0u);
  S::set_modal(app.w, S::kModalOpen | NV_OVERLAY_FLAGS_CLOSE_ON_ESCAPE);
  flush(item.host());
  app.events.clear();
  q.key(Qt::Key_Escape);
  NV_CHECK(key_downs(app, "Escape") == 1u && app.close_count(S::kModal) == 1u && app.close_count() == 1u);

  // Backdrop press: light dismiss, swallowed.
  app.events.clear();
  q.click(QPointF(630.0, 410.0));
  NV_CHECK(app.close_count(S::kModal) == 1u && app.count(NV_INTERACTION_EVENT_PRESS) == 0u);

  // Close: kept alive (nested in its parent, hidden and out of the accessibility tree), content
  // live again, focus back to the opener; reopen reuses it.
  S::set_modal(app.w, 0u);
  flush(item.host());
  spin();
  NV_CHECK(item.focusedNodeId() == S::kTrigger && item.hitTestNode(QPointF(10.0, 10.0), false) == S::kTrigger);
  NV_CHECK(!a11y_find(root, QStringLiteral("Open"))->state().invisible);
  NV_CHECK(a11y_hidden(a11y_find(root, QStringLiteral("Confirm"))));
  S::set_modal(app.w, S::kModalOpen);
  flush(item.host());
  NV_CHECK(item.hitTestNode(item.nodeRect(S::kModalBtn).center(), false) == S::kModalBtn);
  S::set_modal(app.w, 0u);
  flush(item.host());

  // Popover: a press on its anchor keeps it, one elsewhere closes it and still presses below.
  S::set_popover(app.w, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(item.host());
  app.events.clear();
  q.click(QPointF(10.0, 10.0));
  NV_CHECK(app.close_count() == 0u && app.count(NV_INTERACTION_EVENT_PRESS, S::kTrigger) == 1u);
  q.click(QPointF(95.0, 55.0));
  NV_CHECK(app.close_count(S::kPopover) == 1u);
}

void test_quick_modal_focus_contract() {
  ScriptedApp app;
  S::mount(app.w);
  S::mount_nested(app.w);
  QuickHarness q(QSize(640, 420));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  item.forceActiveFocus();
  spin();
  const char* failed = S::modal_focus_contract(
      app.w, [&] { flush(item.host()); }, [&] { return item.focusedNodeId(); },
      [&](uint32_t node) { q.click(item.nodeRect(node).center()); });  // a click focuses
  if (failed != nullptr) std::fprintf(stderr, "qt quick modal focus contract: %s\n", failed);
  NV_CHECK(failed == nullptr);
}

// Picking an open overlay root follows its `nv.transform` (hit where it paints); a singular
// (zero-scale) modal hits nothing yet still blocks the content below.
void test_quick_transformed_overlay_pick() {
  ScriptedApp app;
  S::mount(app.w);
  QuickHarness q(QSize(640, 420));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  S::set_popover(app.w, NV_OVERLAY_FLAGS_OPEN);
  flush(item.host());
  const QRectF pop = item.nodeRect(S::kPopover);
  NV_CHECK(pop.width() == 120.0 && pop.height() == 32.0);
  const QPointF c = pop.center();
  NV_CHECK(item.hitTestNode(c + QPointF(50.0, 0.0)) == S::kPopover);
  NV_CHECK(item.hitTestNode(c + QPointF(0.0, -40.0)) != S::kPopover);

  // rotate(90deg) about its center: 32 wide, 120 tall.
  app.w.set_f32(S::kPopover, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 90.0f);
  flush(item.host());
  NV_CHECK(item.hitTestNode(c) == S::kPopover);
  NV_CHECK(item.hitTestNode(c + QPointF(0.0, -40.0)) == S::kPopover);
  NV_CHECK(item.hitTestNode(c + QPointF(0.0, 55.0)) == S::kPopover);
  NV_CHECK(item.hitTestNode(c + QPointF(50.0, 0.0)) != S::kPopover);
  NV_CHECK(item.hitTestNode(c + QPointF(-50.0, 0.0)) != S::kPopover);

  // translate(200, 0): the old box misses, the moved one hits.
  app.w.set_f32(S::kPopover, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 0.0f);
  app.w.set_f32(S::kPopover, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 200.0f);
  flush(item.host());
  NV_CHECK(item.hitTestNode(c) != S::kPopover && item.hitTestNode(c + QPointF(200.0, 0.0)) == S::kPopover);
  S::set_popover(app.w, 0u);
  flush(item.host());

  // A zero-scale modal paints nothing: its button misses, yet the barrier still swallows.
  S::set_modal(app.w, S::kModalOpen);
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 0.0f);
  flush(item.host());
  const QPointF btn = item.nodeRect(S::kModalBtn).center();
  NV_CHECK(item.hitTestNode(btn) == 0u && item.hitTestNode(QPointF(10.0, 10.0)) == 0u);
  app.w.set_f32(S::kModal, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 1.0f);
  flush(item.host());
  NV_CHECK(item.hitTestNode(btn) == S::kModalBtn);
}

}  // namespace

void nv_test_qt_quick_top_layer() {
  test_quick_top_layer_contract();
  test_quick_modal_focus_contract();
  test_quick_transformed_overlay_pick();
}
