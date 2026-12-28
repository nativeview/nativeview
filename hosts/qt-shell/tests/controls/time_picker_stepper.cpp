// Qt Widgets `nv.time_picker` (`QTimeEdit`) and `nv.stepper` (split `−` / `+` `QToolButton` pair)
// native-view runtime tests:
//   - real `QTimeEdit`: 12h/24h & optional seconds formats, `minimumTime`/`maximumTime`,
//     `specialValueText` placeholder, `userTimeChanged` -> `NV_TIME_PICKER_EVENT_CHANGE` +
//     controlled snapback, `accessibleName`, Rust `KeyDown` ownership, dark QSS, RTL, unconditional
//     `setEnabled`, and focusable child deferral
//   - real split `QToolButton` stepper: per-button boundary enabling, `wraps`, click ->
//     `NV_STEPPER_EVENT_CHANGE` + `COMMIT`, synchronous unmount inside `CHANGE` suppressing stale
//     `COMMIT`, RTL keyboard nav + Rust `KeyDown` ownership, dark QSS, and child deferral
#include <nv/qt/widget_internal.hpp>
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_TIME_PICKER
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>
#endif
#if NV_MOD_STEPPER
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/stepper/state.hpp>
#endif

#include <QCoreApplication>
#include <QKeyEvent>
#include <QTime>
#include <QTimeEdit>
#include <QToolButton>

#include <cmath>

namespace {

#if NV_MOD_TIME_PICKER || NV_MOD_STEPPER
using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
#endif

#if NV_MOD_TIME_PICKER
void test_qt_widget_time_picker_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kTp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kTp);
  size_node(w, kParent, 260.0f, 80.0f);
  size_node(w, kTp, 160.0f, 36.0f);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 52200u);  // 14:30:00
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MIN, 61200u);    // inverted -> [32400, 61200]
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MAX, 32400u);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 60u);
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_USE_24H, false);
  (void)w.set_str(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_PLACEHOLDER, "Pick time");
  (void)w.set_str(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_LABEL, "Alarm");
  w.set_events(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_EVENTS_WORD, NV_TIME_PICKER_EVENT_SET_CHANGE);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kTp};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  widget.resize(260, 80);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* te = qobject_cast<QTimeEdit*>(widget.nativeWidgetForNodeId(kTp));
  NV_CHECK(te != nullptr && te->displayFormat() == QStringLiteral("h:mm AP"));
  NV_CHECK(te->minimumTime() == QTime(9, 0, 0) && te->maximumTime() == QTime(17, 0, 0));
  NV_CHECK(te->time() == QTime(14, 30, 0) && te->isEnabled());
  NV_CHECK(te->accessibleName() == QStringLiteral("Alarm"));

  // Switch to 24h + 15s step updates displayFormat without spurious events.
  const size_t before_fmt = app.events.size();
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_USE_24H, true);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 15u);
  flush(host);
  NV_CHECK(app.events.size() == before_fmt && te->displayFormat() == QStringLiteral("HH:mm:ss"));

  // User time change clamps to max `17:00:00`, emits Change(61200), and snaps back to `14:30:00`.
  const size_t before_ch = app.events.size();
  emit te->userTimeChanged(QTime(20, 0, 0));
  size_t tp_evs = 0u;
  for (size_t i = before_ch; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kTp && app.events[i].ev.table == NV_TABLE_TIME_PICKER_KEY &&
        app.events[i].ev.event == NV_TIME_PICKER_EVENT_CHANGE) {
      NV_CHECK(nv::time_picker::decode_time_payload(app.events[i].ev.payload[0]) == 61200);
      ++tp_evs;
    }
  }
  NV_CHECK(tp_evs == 1u && te->time() == QTime(14, 30, 0));

  // `stepBy(1)` honors `step_seconds = 900` (15m: 14:30 -> 14:45 -> snaps back to 14:30).
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 900u);
  flush(host);
  {
    const size_t before_step = app.events.size();
    te->stepBy(1);
    size_t step_evs = 0u;
    for (size_t i = before_step; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kTp && app.events[i].ev.table == NV_TABLE_TIME_PICKER_KEY &&
          app.events[i].ev.event == NV_TIME_PICKER_EVENT_CHANGE) {
        NV_CHECK(nv::time_picker::decode_time_payload(app.events[i].ev.payload[0]) == 53100);
        ++step_evs;
      }
    }
    NV_CHECK(step_evs == 1u && te->time() == QTime(14, 30, 0));
  }
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_STEP_SECONDS, 15u);
  flush(host);

  // Unset (`kTimeNone`) uses `specialValueText` placeholder and suppresses sentinel emission.
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, static_cast<uint32_t>(-1));
  flush(host);
  NV_CHECK(te->specialValueText() == QStringLiteral("Pick time"));
  NV_CHECK(te->minimumTime() == QTime(8, 59, 59) && te->time() == QTime(8, 59, 59));
  const size_t before_sent = app.events.size();
  emit te->userTimeChanged(QTime(8, 59, 59));
  NV_CHECK(app.events.size() == before_sent);

  // Unbounded `kTimeNone` (`min == kTimeNone`): `stepBy(1)` and Enter select `00:00` cleanly.
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MIN, static_cast<uint32_t>(-1));
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MAX, static_cast<uint32_t>(-1));
  flush(host);
  NV_CHECK(te->minimumTime() == QTime(0, 0, 0) && te->time() == QTime(0, 0, 0));
  {
    const size_t before_zero_step = app.events.size();
    te->stepBy(1);
    size_t z_evs = 0u;
    for (size_t i = before_zero_step; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kTp && app.events[i].ev.table == NV_TABLE_TIME_PICKER_KEY &&
          app.events[i].ev.event == NV_TIME_PICKER_EVENT_CHANGE) {
        NV_CHECK(nv::time_picker::decode_time_payload(app.events[i].ev.payload[0]) == 0);
        ++z_evs;
      }
    }
    NV_CHECK(z_evs == 1u);

    const size_t before_enter = app.events.size();
    QKeyEvent ret_ev(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier);
    QCoreApplication::sendEvent(te, &ret_ev);
    size_t e_evs = 0u;
    for (size_t i = before_enter; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kTp && app.events[i].ev.table == NV_TABLE_TIME_PICKER_KEY &&
          app.events[i].ev.event == NV_TIME_PICKER_EVENT_CHANGE) {
        NV_CHECK(nv::time_picker::decode_time_payload(app.events[i].ev.payload[0]) == 0);
        ++e_evs;
      }
    }
    NV_CHECK(e_evs == 1u);
  }
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MIN, 32400u);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_MAX, 61200u);

  // Restore value + Rust `KeyDown` prevent_default.
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 52200u);
  subscribe(w, kTp, {NV_INTERACTION_EVENT_KEY_DOWN});
  flush(host);
  app.prevent_default_keys = true;
  const size_t before_kd = app.events.size();
  QKeyEvent up_ev(QEvent::KeyPress, Qt::Key_Up, Qt::NoModifier);
  QCoreApplication::sendEvent(te, &up_ev);
  app.prevent_default_keys = false;
  size_t kd_count = 0u, tp_ev_count = 0u;
  for (size_t i = before_kd; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kTp && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
        app.events[i].ev.event == NV_INTERACTION_EVENT_KEY_DOWN) {
      ++kd_count;
    }
    if (app.events[i].ev.node == kTp && app.events[i].ev.table == NV_TABLE_TIME_PICKER_KEY) ++tp_ev_count;
  }
  NV_CHECK(kd_count == 1u && tp_ev_count == 0u && te->time() == QTime(14, 30, 0));

  // Dark QSS + RTL + unconditional `setEnabled` + child deferral.
  w.set(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);
  w.set(kTp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_DISABLED, true);
  flush(host);
  NV_CHECK(te->layoutDirection() == Qt::RightToLeft && !te->isEnabled() && !te->styleSheet().isEmpty());
  (void)w.set_str(kTp, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Updated a11y");
  flush(host);
  NV_CHECK(!te->isEnabled());
  w.set_bool(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_DISABLED, false);
  flush(host);
  NV_CHECK(te->isEnabled());

  text_node(w, kChild, "Custom");
  const uint32_t tp_kids[] = {kChild};
  w.set_children(kTp, tp_kids);
  flush(host);
  NV_CHECK(qobject_cast<QTimeEdit*>(widget.nativeWidgetForNodeId(kTp)) == nullptr);
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(qobject_cast<QTimeEdit*>(widget.nativeWidgetForNodeId(kTp)) != nullptr);
}
#endif

#if NV_MOD_STEPPER
void test_qt_widget_stepper_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kStp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kStp);
  size_node(w, kParent, 200.0f, 80.0f);
  size_node(w, kStp, 94.0f, 32.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 0.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MIN, 0.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MAX, 10.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_STEP, 2.0f);
  w.set_bool(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_WRAPS, false);
  (void)w.set_str(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_LABEL, "Copies");
  w.set_events(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_EVENTS_WORD,
               NV_STEPPER_EVENT_SET_CHANGE | NV_STEPPER_EVENT_SET_COMMIT);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kStp};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  widget.resize(200, 80);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  QWidget* root = widget.nativeWidgetForNodeId(kStp);
  NV_CHECK(root != nullptr && root->isEnabled());
  const auto btns = root->findChildren<QToolButton*>();
  NV_CHECK(btns.size() == 2);
  QToolButton* dec_btn = btns[0]->property("nvStepperDelta").toInt() < 0 ? btns[0] : btns[1];
  QToolButton* inc_btn = btns[0]->property("nvStepperDelta").toInt() > 0 ? btns[0] : btns[1];
  NV_CHECK(!dec_btn->isEnabled() && inc_btn->isEnabled());

  // Clicking `+` emits Change(2.0) + Commit(2.0).
  const size_t before_inc = app.events.size();
  inc_btn->click();
  size_t changes = 0u, commits = 0u;
  for (size_t i = before_inc; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
      const auto v = nv::stepper::decode_stepper_value(app.events[i].ev.payload[0]);
      NV_CHECK(v.has_value() && std::fabs(*v - 2.0f) < 1e-5f);
      if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++changes;
      if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++commits;
    }
  }
  NV_CHECK(changes == 1u && commits == 1u);

  // `wraps == true` enables decrement at min and wraps to `10.0`.
  w.set_bool(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_WRAPS, true);
  w.set(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);
  flush(host);
  NV_CHECK(dec_btn->isEnabled() && !root->styleSheet().isEmpty());
  const size_t before_wrap = app.events.size();
  dec_btn->click();
  size_t wch = 0u, wcm = 0u;
  for (size_t i = before_wrap; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
      const auto v = nv::stepper::decode_stepper_value(app.events[i].ev.payload[0]);
      NV_CHECK(v.has_value() && std::fabs(*v - 10.0f) < 1e-5f);
      if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++wch;
      if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++wcm;
    }
  }
  NV_CHECK(wch == 1u && wcm == 1u);

  // Child deferral + restore.
  text_node(w, kChild, "Custom");
  const uint32_t stp_kids[] = {kChild};
  w.set_children(kStp, stp_kids);
  flush(host);
  NV_CHECK(widget.nativeWidgetForNodeId(kStp)->findChildren<QToolButton*>().isEmpty());
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  const auto btns2 = widget.nativeWidgetForNodeId(kStp)->findChildren<QToolButton*>();
  NV_CHECK(btns2.size() == 2);
  QToolButton* inc2 = btns2[0]->property("nvStepperDelta").toInt() > 0 ? btns2[0] : btns2[1];

  // Unmounting synchronously inside `CHANGE` must not UAF or emit stale `COMMIT`.
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.node == kStp && e.ev.table == NV_TABLE_STEPPER_KEY && e.ev.event == NV_STEPPER_EVENT_CHANGE) {
      a.w.detach(kStp, NV_TABLE_STEPPER_DESC);
    }
  };
  const size_t before_unmount = app.events.size();
  inc2->click();
  size_t ch2 = 0u, cm2 = 0u;
  for (size_t i = before_unmount; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kStp && app.events[i].ev.table == NV_TABLE_STEPPER_KEY) {
      if (app.events[i].ev.event == NV_STEPPER_EVENT_CHANGE) ++ch2;
      if (app.events[i].ev.event == NV_STEPPER_EVENT_COMMIT) ++cm2;
    }
  }
  NV_CHECK(ch2 == 1u && cm2 == 0u);
  spin();
}
#endif

}  // namespace

void nv_test_qt_time_picker_stepper() {
#if NV_MOD_TIME_PICKER
  test_qt_widget_time_picker_behavior();
#endif
#if NV_MOD_STEPPER
  test_qt_widget_stepper_behavior();
#endif
}
