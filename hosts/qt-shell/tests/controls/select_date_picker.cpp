// Qt Widgets `nv.select` (`QComboBox`) and `nv.date_picker` (`QDateEdit`) native-view runtime tests:
//   - real `QComboBox`: placeholder (`currentIndex() == -1`), disabled rows (`Qt::ItemIsEnabled`),
//     `activated(int)` -> `NV_SELECT_EVENT_CHANGE` + controlled snapback, Rust `KeyDown` ownership,
//     in-place resource update, RTL, unconditional `setEnabled`, and focusable child deferral
//   - real `QDateEdit`: `calendarPopup() == true`, `displayFormat() == "yyyy-MM-dd"`, normalized
//     min/max bounds, `userDateChanged` -> `NV_DATE_PICKER_EVENT_CHANGE` + controlled snapback,
//     Rust `KeyDown` ownership, RTL, unconditional `setEnabled`, and focusable child deferral
#include <nv/qt/widget_internal.hpp>
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>

#include <QCalendarWidget>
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

  // Real in-place resource mutation updates `QComboBox` items via `ResourceUsers`.
  const std::array<nv::select::SelectOptionView, 2> opts2{{{"us", "USA", false}, {"jp", "Nippon", false}}};
  w.define_resource(kOptsRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(opts2));
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 1u);
  flush(host);
  NV_CHECK(cb->count() == 2 && cb->itemText(0) == QStringLiteral("USA") && cb->itemText(1) == QStringLiteral("Nippon"));
  NV_CHECK(cb->currentIndex() == 1);
  // Restore original 3 options + index 2 for remaining assertions.
  w.define_resource(kOptsRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(opts));
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 2u);
  flush(host);
  NV_CHECK(cb->count() == 3 && cb->currentIndex() == 2);

  // Explicit `Visual::border_radius(0.0)` emits `border-radius: 0.00px` in QSS.
  w.set(kSel, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 0u);
  flush(host);
  NV_CHECK(cb->styleSheet().contains(QStringLiteral("border-radius: 0.00px")));

  // Rust `KeyDown` prevent_default: ArrowDown dispatches KeyDown and does NOT step `QComboBox`.
  subscribe(w, kSel, {NV_INTERACTION_EVENT_KEY_DOWN});
  flush(host);
  app.prevent_default_keys = true;
  const size_t before_kd = app.events.size();
  QKeyEvent down_ev(QEvent::KeyPress, Qt::Key_Down, Qt::NoModifier);
  QCoreApplication::sendEvent(cb, &down_ev);
  app.prevent_default_keys = false;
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

  const auto count_dp_ev = [&](size_t from, int32_t expected) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kDp && app.events[i].ev.table == NV_TABLE_DATE_PICKER_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_DATE_PICKER_EVENT_CHANGE)) {
        NV_CHECK(nv::date_picker::decode_date_payload(app.events[i].ev.payload[0]) == expected);
        ++n;
      }
    }
    return n;
  };

  // User date change clamps to bounds, emits Change, and snaps back to controlled `2026-06-15`.
  const size_t before_ch = app.events.size();
  emit de->userDateChanged(QDate(2027, 3, 10));
  NV_CHECK(count_dp_ev(before_ch, 20261231) == 1u && de->date() == QDate(2026, 6, 15));

  // `kDateNone` (`value == 0`) renders placeholder via `specialValueText`, allows picking `min`,
  // suppresses sentinel noise, and restores unbounded `[100-01-01, 9999-12-31]` when min/max clear.
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, 0u);
  (void)w.set_str(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_PLACEHOLDER, "Pick a day");
  flush(host);
  NV_CHECK(de->specialValueText() == QStringLiteral("Pick a day"));
  NV_CHECK(de->minimumDate() == QDate(2025, 12, 31) && de->date() == QDate(2025, 12, 31));
  const size_t before_sent = app.events.size();
  emit de->userDateChanged(QDate(2025, 12, 31));
  NV_CHECK(app.events.size() == before_sent);
  const size_t before_min_pick = app.events.size();
  emit de->userDateChanged(QDate(2026, 1, 1));
  NV_CHECK(count_dp_ev(before_min_pick, 20260101) == 1u && de->date() == QDate(2025, 12, 31));

  // Clearing bounds restores `[100-01-01, 9999-12-31]`; clicking `today` or floor `100-01-01` dispatches.
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MIN, 0u);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MAX, 0u);
  flush(host);
  NV_CHECK(de->minimumDate() == QDate(100, 1, 1) && de->maximumDate() == QDate(9999, 12, 31));
  NV_CHECK(de->date() == QDate(100, 1, 1) && de->specialValueText() == QStringLiteral("Pick a day"));
  const QDate today = QDate::currentDate();
  const auto today_packed = nv::date_picker::pack_date(today.year(), static_cast<uint8_t>(today.month()),
                                                       static_cast<uint8_t>(today.day()));
  NV_CHECK(today_packed.has_value());
  const size_t before_today = app.events.size();
  emit de->userDateChanged(today);
  NV_CHECK(count_dp_ev(before_today, *today_packed) == 1u && de->date() == QDate(100, 1, 1));
  NV_CHECK(de->calendarWidget() != nullptr);
  const size_t before_floor_click = app.events.size();
  emit de->calendarWidget()->clicked(QDate(100, 1, 1));
  NV_CHECK(count_dp_ev(before_floor_click, 1000101) == 1u && de->date() == QDate(100, 1, 1));

  // Pre-floor bounds (`0050-12-31` .. `0080-01-01`) clamp monotonically without inverting `min > max`.
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MIN, 501231u);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MAX, 800101u);
  flush(host);
  NV_CHECK(de->minimumDate() == QDate(100, 1, 1) && de->maximumDate() == QDate(100, 1, 1));

  // Restore controlled `2026-06-15` in `[2026-01-01, 2026-12-31]` for KeyDown check.
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MIN, 20260101u);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_MAX, 20261231u);
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, 20260615u);
  flush(host);
  NV_CHECK(de->specialValueText().isEmpty() && de->date() == QDate(2026, 6, 15));

  // Rust `KeyDown` prevent_default suppresses `QDateEdit` from stepping date on ArrowUp.
  subscribe(w, kDp, {NV_INTERACTION_EVENT_KEY_DOWN});
  flush(host);
  app.prevent_default_keys = true;
  const size_t before_kd = app.events.size();
  QKeyEvent up_ev(QEvent::KeyPress, Qt::Key_Up, Qt::NoModifier);
  QCoreApplication::sendEvent(de, &up_ev);
  app.prevent_default_keys = false;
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
