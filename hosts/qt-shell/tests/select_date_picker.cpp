// Qt Widgets `nv.select` (`QComboBox`) and `nv.date_picker` (`QDateEdit`) native-view runtime tests:
//   - real `QComboBox`: placeholder (`currentIndex() == -1`), disabled rows (`Qt::ItemIsEnabled`),
//     `activated(int)` -> `NV_SELECT_EVENT_CHANGE` + controlled snapback, Rust `KeyDown` ownership,
//     in-place resource update, RTL, unconditional `setEnabled`, and focusable child deferral
//   - real `QDateEdit`: `calendarPopup() == true`, `displayFormat() == "yyyy-MM-dd"`, normalized
//     min/max bounds, `userDateChanged` -> `NV_DATE_PICKER_EVENT_CHANGE` + controlled snapback,
//     Rust `KeyDown` ownership, RTL, unconditional `setEnabled`, and focusable child deferral
#include <nv/qt/widget_internal.hpp>
#include "helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>

#include <QComboBox>
#include <QCoreApplication>
#include <QDate>
#include <QDateEdit>
#include <QKeyEvent>
#include <QStandardItemModel>

#include <array>

namespace {

#if NV_MOD_SELECT || NV_MOD_DATE_PICKER
using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
#endif

#if NV_MOD_SELECT
void test_qt_widget_select_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kSel = 3u;
  constexpr uint32_t kChild = 4u;
  constexpr uint32_t kOptsRes = 51u;

  const std::array<nv::select::SelectOptionView, 3> opts{{
      {"us", "United States", false},
      {"de", "Germany", true},
      {"jp", "Japan", false},
  }};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kSel);
  size_node(w, kParent, 260.0f, 80.0f);
  size_node(w, kSel, 180.0f, 36.0f);
  w.define_resource(kOptsRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(opts));
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_OPTIONS, kOptsRes);
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(-1));
  (void)w.set_str(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_PLACEHOLDER, "Pick country");
  (void)w.set_str(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_LABEL, "Country");
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_TINT, h::rgba(37, 99, 235));
  w.set_events(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_EVENTS_WORD, NV_SELECT_EVENT_SET_CHANGE);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kSel};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  widget.resize(260, 80);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* cb = qobject_cast<QComboBox*>(widget.nativeWidgetForNodeId(kSel));
  NV_CHECK(cb != nullptr && cb->count() == 3 && cb->currentIndex() == -1 && cb->isEnabled());
  NV_CHECK(cb->placeholderText() == QStringLiteral("Pick country"));
  auto* model = qobject_cast<QStandardItemModel*>(cb->model());
  NV_CHECK(model != nullptr);
  NV_CHECK((model->item(0)->flags() & Qt::ItemIsEnabled) != 0);
  NV_CHECK((model->item(1)->flags() & Qt::ItemIsEnabled) == 0);
  NV_CHECK((model->item(2)->flags() & Qt::ItemIsEnabled) != 0);

  // Disabled option activation is ignored and snaps back to -1.
  const size_t before_dis = app.events.size();
  emit cb->activated(1);
  NV_CHECK(app.events.size() == before_dis && cb->currentIndex() == -1);

  // Enabled option activation emits Change(2) and snaps back to -1 (controlled).
  const size_t before_act = app.events.size();
  emit cb->activated(2);
  size_t sel_changes = 0u;
  for (size_t i = before_act; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kSel && app.events[i].ev.table == NV_TABLE_SELECT_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_SELECT_EVENT_CHANGE)) {
      NV_CHECK(nv::select::decode_select_index(app.events[i].ev.payload[0]) == 2u);
      ++sel_changes;
    }
  }
  NV_CHECK(sel_changes == 1u && cb->currentIndex() == -1);

  // Programmatic sync updates currentIndex without emitting Change.
  const size_t before_sync = app.events.size();
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 2u);
  flush(host);
  NV_CHECK(cb->currentIndex() == 2 && app.events.size() == before_sync);
  NV_CHECK(widget.accessibilityInfoForNodeId(kSel)->value_text == QStringLiteral("Japan"));

  // Rust `KeyDown` ownership: ArrowDown dispatches KeyDown and does NOT step `QComboBox`.
  subscribe(w, kSel, {NV_INTERACTION_EVENT_KEY_DOWN});
  flush(host);
  const size_t before_kd = app.events.size();
  QKeyEvent down_ev(QEvent::KeyPress, Qt::Key_Down, Qt::NoModifier);
  QCoreApplication::sendEvent(cb, &down_ev);
  size_t kd_count = 0u, sel_ev_count = 0u;
  for (size_t i = before_kd; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kSel && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_KEY_DOWN)) {
      ++kd_count;
    }
    if (app.events[i].ev.node == kSel && app.events[i].ev.table == NV_TABLE_SELECT_KEY) ++sel_ev_count;
  }
  NV_CHECK(kd_count == 1u && sel_ev_count == 0u && cb->currentIndex() == 2);

  // RTL + unconditional `setEnabled` across a11y-only mutation + ancestor disabled.
  w.set(kSel, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_DISABLED, 1u);
  flush(host);
  NV_CHECK(cb->layoutDirection() == Qt::RightToLeft && !cb->isEnabled());
  (void)w.set_str(kSel, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Updated a11y");
  flush(host);
  NV_CHECK(!cb->isEnabled());
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_DISABLED, 0u);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(!cb->isEnabled());
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(cb->isEnabled());

  // Child deferral remounts away from `QComboBox`; `display: none` restores `QComboBox`.
  text_node(w, kChild, "Custom");
  const uint32_t sel_kids[] = {kChild};
  w.set_children(kSel, sel_kids);
  flush(host);
  QWidget* deferred = widget.nativeWidgetForNodeId(kSel);
  NV_CHECK(deferred != nullptr && qobject_cast<QComboBox*>(deferred) == nullptr &&
           deferred->focusPolicy() != Qt::NoFocus);

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(qobject_cast<QComboBox*>(widget.nativeWidgetForNodeId(kSel)) != nullptr);
}
#endif

#if NV_MOD_DATE_PICKER
void test_qt_widget_date_picker_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kDp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kDp);
  size_node(w, kParent, 260.0f, 80.0f);
  size_node(w, kDp, 160.0f, 36.0f);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, 20260615u);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MIN, 20261231u);  // inverted -> normalized
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MAX, 20260101u);
  (void)w.set_str(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_LABEL, "Start date");
  w.set_events(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_EVENTS_WORD, NV_DATE_PICKER_EVENT_SET_CHANGE);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kDp};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  widget.resize(260, 80);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* de = qobject_cast<QDateEdit*>(widget.nativeWidgetForNodeId(kDp));
  NV_CHECK(de != nullptr && de->calendarPopup() && de->displayFormat() == QStringLiteral("yyyy-MM-dd"));
  NV_CHECK(de->minimumDate() == QDate(2026, 1, 1) && de->maximumDate() == QDate(2026, 12, 31));
  NV_CHECK(de->date() == QDate(2026, 6, 15) && de->isEnabled());

  // User date change clamps to bounds, emits Change, and snaps back to controlled `2026-06-15`.
  const size_t before_ch = app.events.size();
  emit de->userDateChanged(QDate(2027, 3, 10));
  size_t dp_changes = 0u;
  for (size_t i = before_ch; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kDp && app.events[i].ev.table == NV_TABLE_DATE_PICKER_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_DATE_PICKER_EVENT_CHANGE)) {
      NV_CHECK(nv::date_picker::decode_date_payload(app.events[i].ev.payload[0]) == 20261231);
      ++dp_changes;
    }
  }
  NV_CHECK(dp_changes == 1u && de->date() == QDate(2026, 6, 15));

  // Rust `KeyDown` ownership prevents `QDateEdit` from stepping date on ArrowUp.
  subscribe(w, kDp, {NV_INTERACTION_EVENT_KEY_DOWN});
  flush(host);
  const size_t before_kd = app.events.size();
  QKeyEvent up_ev(QEvent::KeyPress, Qt::Key_Up, Qt::NoModifier);
  QCoreApplication::sendEvent(de, &up_ev);
  size_t kd_count = 0u, dp_ev_count = 0u;
  for (size_t i = before_kd; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kDp && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_KEY_DOWN)) {
      ++kd_count;
    }
    if (app.events[i].ev.node == kDp && app.events[i].ev.table == NV_TABLE_DATE_PICKER_KEY) ++dp_ev_count;
  }
  NV_CHECK(kd_count == 1u && dp_ev_count == 0u && de->date() == QDate(2026, 6, 15));

  // RTL + unconditional `setEnabled` across a11y-only mutation + ancestor disabled.
  w.set(kDp, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_DISABLED, 1u);
  flush(host);
  NV_CHECK(de->layoutDirection() == Qt::RightToLeft && !de->isEnabled());
  (void)w.set_str(kDp, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Updated a11y");
  flush(host);
  NV_CHECK(!de->isEnabled());
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_DISABLED, 0u);
  flush(host);
  NV_CHECK(de->isEnabled());

  // Child deferral remounts away from `QDateEdit`; `display: none` restores `QDateEdit`.
  text_node(w, kChild, "Custom");
  const uint32_t dp_kids[] = {kChild};
  w.set_children(kDp, dp_kids);
  flush(host);
  NV_CHECK(qobject_cast<QDateEdit*>(widget.nativeWidgetForNodeId(kDp)) == nullptr);

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(qobject_cast<QDateEdit*>(widget.nativeWidgetForNodeId(kDp)) != nullptr);
}
#endif

}  // namespace

void nv_test_qt_select_date_picker() {
#if NV_MOD_SELECT
  test_qt_widget_select_behavior();
#endif
#if NV_MOD_DATE_PICKER
  test_qt_widget_date_picker_behavior();
#endif
}
