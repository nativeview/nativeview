// Qt Widgets `nv.segmented_control` (`QHBoxLayout` + `QButtonGroup` + checkable `QPushButton`s)
// and `nv.color_picker` (swatch `QPushButton` + `QColorDialog`) native-view runtime tests.
#include <nv/qt/widget_internal.hpp>
#include "helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>

#include <QButtonGroup>
#include <QColor>
#include <QColorDialog>
#include <QCoreApplication>
#include <QKeyEvent>
#include <QPushButton>

#include <array>

namespace {

#if NV_MOD_SEGMENTED_CONTROL || NV_MOD_COLOR_PICKER
using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
#endif

#if NV_MOD_SEGMENTED_CONTROL
void test_qt_widget_segmented_control_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kSeg = 3u;
  constexpr uint32_t kChild = 4u;
  constexpr uint32_t kOptsRes = 71u;

  const std::array<nv::segmented_control::SegmentOptionView, 3> opts{{
      {"d", "Day", false},
      {"w", "Week", true},
      {"m", "Month", false},
  }};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kSeg);
  size_node(w, kParent, 280.0f, 80.0f);
  size_node(w, kSeg, 240.0f, 32.0f);
  w.define_resource(kOptsRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(opts));
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, kOptsRes);
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 0u);
  (void)w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_LABEL, "Period");
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_TINT, h::rgba(37, 99, 235));
  w.set_events(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD,
               NV_SEGMENTED_CONTROL_EVENT_SET_CHANGE);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kSeg};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  widget.resize(280, 80);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  QWidget* seg_root = widget.nativeWidgetForNodeId(kSeg);
  NV_CHECK(seg_root != nullptr && seg_root->objectName() == QStringLiteral("nvSegRoot"));
  auto* group = seg_root->findChild<QButtonGroup*>();
  NV_CHECK(group != nullptr && group->buttons().size() == 3);
  auto* b0 = qobject_cast<QPushButton*>(group->button(0));
  auto* b1 = qobject_cast<QPushButton*>(group->button(1));
  auto* b2 = qobject_cast<QPushButton*>(group->button(2));
  NV_CHECK(b0 != nullptr && b1 != nullptr && b2 != nullptr);
  NV_CHECK(b0->isChecked() && !b1->isChecked() && !b2->isChecked());
  NV_CHECK(b0->isEnabled() && !b1->isEnabled() && b2->isEnabled());

  const auto count_seg_ev = [&](size_t from, std::optional<size_t> expected) {
    size_t n = 0u;
    for (size_t i = from; i < app.events.size(); ++i) {
      if (app.events[i].ev.node == kSeg && app.events[i].ev.table == NV_TABLE_SEGMENTED_CONTROL_KEY &&
          app.events[i].ev.event == static_cast<uint32_t>(NV_SEGMENTED_CONTROL_EVENT_CHANGE)) {
        NV_CHECK(nv::segmented_control::decode_segment_index(app.events[i].ev.payload[0]) == expected);
        ++n;
      }
    }
    return n;
  };

  // Clicking disabled segment emits 0 events and keeps b0 checked.
  const size_t before_dis = app.events.size();
  emit group->idClicked(1);
  NV_CHECK(app.events.size() == before_dis && b0->isChecked() && !b1->isChecked());

  // Clicking enabled segment 2 emits Change(2) and snaps back to b0 (controlled).
  const size_t before_click = app.events.size();
  b2->click();
  NV_CHECK(count_seg_ev(before_click, 2u) == 1u && b0->isChecked() && !b2->isChecked());

  // ArrowRight skips disabled segment 1 -> emits Change(2).
  const size_t before_nav = app.events.size();
  QKeyEvent right_ev(QEvent::KeyPress, Qt::Key_Right, Qt::NoModifier);
  QCoreApplication::sendEvent(b0, &right_ev);
  NV_CHECK(count_seg_ev(before_nav, 2u) == 1u && b0->isChecked());

  // Programmatic unselected (`-1`) clears all checked buttons without spurious events.
  const size_t before_clear = app.events.size();
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, static_cast<uint32_t>(-1));
  flush(host);
  NV_CHECK(!b0->isChecked() && !b1->isChecked() && !b2->isChecked() && app.events.size() == before_clear);

  // Restore index 0 and verify Rust `KeyDown` ownership suppresses native arrow stepping.
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 0u);
  subscribe(w, kSeg, {NV_INTERACTION_EVENT_KEY_DOWN});
  flush(host);
  const size_t before_kd = app.events.size();
  QKeyEvent right_ev2(QEvent::KeyPress, Qt::Key_Right, Qt::NoModifier);
  QCoreApplication::sendEvent(b0, &right_ev2);
  size_t kd_cnt = 0u, seg_cnt = 0u;
  for (size_t i = before_kd; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kSeg && app.events[i].ev.table == NV_TABLE_INTERACTION_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_INTERACTION_EVENT_KEY_DOWN)) {
      ++kd_cnt;
    }
    if (app.events[i].ev.node == kSeg && app.events[i].ev.table == NV_TABLE_SEGMENTED_CONTROL_KEY) ++seg_cnt;
  }
  NV_CHECK(kd_cnt == 1u && seg_cnt == 0u);

  // Dark color scheme + RTL + ancestor disabled.
  w.set(kSeg, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_COLOR_SCHEME, NV_COLOR_SCHEME_HINT_DARK);
  w.set(kSeg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 1u);
  flush(host);
  NV_CHECK(seg_root->layoutDirection() == Qt::RightToLeft && !seg_root->isEnabled());
  NV_CHECK(seg_root->styleSheet().contains(QStringLiteral("rgba(30, 41, 59, 255)")));
  w.set(kParent, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, 0u);
  flush(host);
  NV_CHECK(seg_root->isEnabled());

  // Child deferral remounts away from `nvSegRoot`; `display: none` restores it.
  text_node(w, kChild, "Custom");
  const uint32_t seg_kids[] = {kChild};
  w.set_children(kSeg, seg_kids);
  flush(host);
  NV_CHECK(widget.nativeWidgetForNodeId(kSeg)->objectName() != QStringLiteral("nvSegRoot"));

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(widget.nativeWidgetForNodeId(kSeg)->objectName() == QStringLiteral("nvSegRoot"));
}
#endif

#if NV_MOD_COLOR_PICKER
void test_qt_widget_color_picker_behavior() {
  constexpr uint32_t kParent = 2u;
  constexpr uint32_t kCp = 3u;
  constexpr uint32_t kChild = 4u;

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  w.create(kCp);
  size_node(w, kParent, 200.0f, 80.0f);
  size_node(w, kCp, 120.0f, 32.0f);
  w.set(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(37, 99, 235, 128));
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, true);
  (void)w.set_str(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_LABEL, "Fill");
  w.set_events(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_EVENTS_WORD,
               NV_COLOR_PICKER_EVENT_SET_CHANGE | NV_COLOR_PICKER_EVENT_SET_COMMIT);
  const uint32_t root_kids[] = {kParent};
  const uint32_t parent_kids[] = {kCp};
  w.set_children(1u, root_kids);
  w.set_children(kParent, parent_kids);

  NvQtWidget widget;
  widget.resize(200, 80);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  auto* btn = qobject_cast<QPushButton*>(widget.nativeWidgetForNodeId(kCp));
  NV_CHECK(btn != nullptr && btn->isEnabled());
  NV_CHECK(btn->property("nvColorHex").toString() == QStringLiteral("#2563eb80"));
  NV_CHECK(widget.accessibilityInfoForNodeId(kCp)->value_text == QStringLiteral("#2563eb80"));

  // Clicking launches `QColorDialog` with `ShowAlphaChannel`; live `currentColorChanged` -> Change,
  // `colorSelected` -> Commit, and controlled snapback restores `#2563eb80`.
  btn->click();
  auto* dlg = btn->findChild<QColorDialog*>(QStringLiteral("nvColorPickerDialog"));
  NV_CHECK(dlg != nullptr && dlg->testOption(QColorDialog::ShowAlphaChannel));

  const size_t before_live = app.events.size();
  emit dlg->currentColorChanged(QColor(0x10, 0xB9, 0x81, 0x60));
  emit dlg->colorSelected(QColor(0x10, 0xB9, 0x81, 0x60));
  size_t ch = 0u, cm = 0u;
  for (size_t i = before_live; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kCp && app.events[i].ev.table == NV_TABLE_COLOR_PICKER_KEY) {
      NV_CHECK(app.events[i].ev.payload[0] == h::rgba(0x10, 0xB9, 0x81, 0x60));
      if (app.events[i].ev.event == static_cast<uint32_t>(NV_COLOR_PICKER_EVENT_CHANGE)) ++ch;
      if (app.events[i].ev.event == static_cast<uint32_t>(NV_COLOR_PICKER_EVENT_COMMIT)) ++cm;
    }
  }
  NV_CHECK(ch == 1u && cm == 1u);
  NV_CHECK(dlg->currentColor() == QColor(37, 99, 235, 128));

  // Disabling `supports_alpha` turns off `ShowAlphaChannel` and forces emitted alpha to 0xFF.
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, false);
  flush(host);
  NV_CHECK(!dlg->testOption(QColorDialog::ShowAlphaChannel));
  NV_CHECK(btn->property("nvColorHex").toString() == QStringLiteral("#2563eb"));
  const size_t before_opaque = app.events.size();
  emit dlg->colorSelected(QColor(0xFF, 0x00, 0x00, 0x40));
  bool saw_opaque_commit = false;
  for (size_t i = before_opaque; i < app.events.size(); ++i) {
    if (app.events[i].ev.node == kCp && app.events[i].ev.table == NV_TABLE_COLOR_PICKER_KEY &&
        app.events[i].ev.event == static_cast<uint32_t>(NV_COLOR_PICKER_EVENT_COMMIT)) {
      NV_CHECK(app.events[i].ev.payload[0] == h::rgba(0xFF, 0x00, 0x00, 0xFF));
      saw_opaque_commit = true;
    }
  }
  NV_CHECK(saw_opaque_commit);

  // Child deferral remounts away from `QPushButton`; `display: none` restores `QPushButton`.
  text_node(w, kChild, "Custom");
  const uint32_t cp_kids[] = {kChild};
  w.set_children(kCp, cp_kids);
  flush(host);
  NV_CHECK(qobject_cast<QPushButton*>(widget.nativeWidgetForNodeId(kCp)) == nullptr);

  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  flush(host);
  NV_CHECK(qobject_cast<QPushButton*>(widget.nativeWidgetForNodeId(kCp)) != nullptr);
}
#endif

}  // namespace

void nv_test_qt_segmented_color_picker() {
#if NV_MOD_SEGMENTED_CONTROL
  test_qt_widget_segmented_control_behavior();
#endif
#if NV_MOD_COLOR_PICKER
  test_qt_widget_color_picker_behavior();
#endif
}
