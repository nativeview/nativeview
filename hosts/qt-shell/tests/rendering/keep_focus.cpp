// Qt Widgets `Interaction.keep_focus_on_press`: clicking a keep-focus button (a toolbar button)
// presses it but leaves the focused `QLineEdit` editing (its frame takes Tab focus, never click
// focus); a plain focusable button, and the same button once the flag clears, take focus on click.
#include <nv/qt/widget.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <QLineEdit>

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

}  // namespace

void nv_test_qt_keep_focus_on_press() { test_keep_focus_on_press_click(); }
