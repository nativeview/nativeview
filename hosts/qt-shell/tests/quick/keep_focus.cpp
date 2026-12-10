// Qt Quick `Interaction.keep_focus_on_press`: clicking a keep-focus button (a toolbar button)
// presses it but leaves the focused field focused (`press_focus` stops at the keeper); a plain
// focusable button, and the same button once the flag clears, take focus on click.
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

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

}  // namespace

void nv_test_qt_quick_keep_focus_on_press() { test_quick_keep_focus_on_press_click(); }
