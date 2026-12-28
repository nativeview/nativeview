// Qt 6 Widgets Item 1+2 parity tests: `set_leaf_measurer` intrinsic sizing for all 11 native
// controls, `owns_native_pointer` primary `POINTER_DOWN` suppression (via both direct dispatch and
// real `QMouseEvent` / `PressFilter`, preserving top-layer light-dismiss & modal barriers), and
// live Kitchen Sink Forms cdylib verification.
#include <nv/qt/widget_internal.hpp>
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_BUTTON && NV_MOD_TOGGLE && NV_MOD_PROGRESS && NV_MOD_CHECKBOX && NV_MOD_SLIDER && NV_MOD_SELECT && \
    NV_MOD_DATE_PICKER && NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER && NV_MOD_TIME_PICKER && NV_MOD_STEPPER
#include <nv/button/nv_button_policy.generated.h>
#include <nv/button/nv_button_tables.generated.h>
#include <nv/checkbox/nv_checkbox_policy.generated.h>
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/color_picker/nv_color_picker_policy.generated.h>
#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/date_picker/nv_date_picker_policy.generated.h>
#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/progress/nv_progress_policy.generated.h>
#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/segmented_control/nv_segmented_control_policy.generated.h>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>
#include <nv/select/nv_select_policy.generated.h>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>
#include <nv/slider/nv_slider_policy.generated.h>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/stepper/nv_stepper_policy.generated.h>
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/time_picker/nv_time_picker_policy.generated.h>
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/toggle/nv_toggle_policy.generated.h>
#include <nv/toggle/nv_toggle_tables.generated.h>

#include <nv/host/detail/runtime_scene_guard.hpp>

#include <QComboBox>
#include <QPushButton>

#include <algorithm>
#include <array>
#include <cstdlib>
#include <string>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

NvLayoutRect scene_rect(QtHost& host, uint32_t node_id) {
  auto guard = host.session().runtime().acquire_scene();
  NV_CHECK(guard.has_value());
  const uint32_t idx = h::node_index(node_id);
  NV_CHECK(idx < guard->reader().node_capacity());
  const NvLayoutRect* r = guard->reader().rect(idx);
  NV_CHECK(r != nullptr);
  return *r;
}

NvLayoutRect overlay_rect(QtHost& host, uint32_t node_id) {
  auto guard = host.session().runtime().acquire_scene();
  NV_CHECK(guard.has_value());
  for (const NvOverlayItem& ov : guard->reader().overlays()) {
    if (ov.node_id == node_id) return NvLayoutRect{ov.x, ov.y, ov.width, ov.height};
  }
  NV_CHECK(false);
  return NvLayoutRect{};
}

size_t count_pointer_event(const std::vector<RecordedEvent>& evs, size_t from, uint32_t node_id,
                           NvInteractionEvent kind) {
  size_t n = 0u;
  for (size_t i = from; i < evs.size(); ++i) {
    if (evs[i].ev.node == node_id && evs[i].ev.table == NV_TABLE_INTERACTION_KEY &&
        evs[i].ev.event == static_cast<uint32_t>(kind)) {
      ++n;
    }
  }
  return n;
}

size_t count_pointer_down(const std::vector<RecordedEvent>& evs, size_t from, uint32_t node_id) {
  return count_pointer_event(evs, from, node_id, NV_INTERACTION_EVENT_POINTER_DOWN);
}

void test_qt_widget_all_eleven_controls_intrinsic_sizing() {
  constexpr uint32_t kBtn = 2u, kToggle = 3u, kProg = 4u, kCb = 5u, kSlH = 6u, kSlV = 7u, kSel = 8u, kDp = 9u,
                     kSeg = 10u, kCp = 11u, kTp = 12u, kStp = 13u, kChild = 14u;
  constexpr uint32_t kSelRes = 90u, kSegRes = 91u;

  const std::array<nv::select::SelectOptionView, 2> sel_opts{{{"a", "Alpha", false}, {"b", "Beta", false}}};
  const std::array<nv::segmented_control::SegmentOptionView, 3> seg_opts{{
      {"d", "Day", false},
      {"w", "Week", false},
      {"m", "Month", false},
  }};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START);

  for (uint32_t id = kBtn; id <= kStp; ++id) w.create(id);
  (void)w.set_str(kBtn, NV_TABLE_BUTTON_DESC, NV_TABLE_BUTTON_LABEL, "Submit");
  w.set(kToggle, NV_TABLE_TOGGLE_DESC, NV_TABLE_TOGGLE_CHECKED, 1u);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_VALUE, 40.0f);
  w.set_f32(kProg, NV_TABLE_PROGRESS_DESC, NV_TABLE_PROGRESS_TOTAL, 100.0f);
  w.set(kCb, NV_TABLE_CHECKBOX_DESC, NV_TABLE_CHECKBOX_STATE, NV_CHECKBOX_STATE_CHECKED);
  w.set_f32(kSlH, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 50.0f);
  w.set_f32(kSlH, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(kSlH, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  w.set_f32(kSlV, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 25.0f);
  w.set_f32(kSlV, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(kSlV, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  w.set_bool(kSlV, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VERTICAL, true);
  w.define_resource(kSelRes, nv::select::kSelectOptionsKind, nv::select::encode_select_options_bytes(sel_opts));
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_OPTIONS, kSelRes);
  w.set(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SELECTED_INDEX, 0u);
  (void)w.set_str(kSel, NV_TABLE_SELECT_DESC, NV_TABLE_SELECT_SIZING_LABELS, "Alpha\nBeta");
  w.set(kDp, NV_TABLE_DATE_PICKER_DESC, NV_TABLE_DATE_PICKER_VALUE, 20261208u);
  w.define_resource(kSegRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(seg_opts));
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, kSegRes);
  (void)w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, "Day\nWeek\nMonth");
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 0u);
  w.set(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(37, 99, 235));
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 52200u);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 5.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MIN, 0.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MAX, 10.0f);

  const uint32_t kids[] = {kBtn, kToggle, kProg, kCb, kSlH, kSlV, kSel, kDp, kSeg, kCp, kTp, kStp};
  w.set_children(1u, kids);

  NvQtWidget widget(QtHostConfig{.surface_id = 1u, .width = 600.0f, .height = 900.0f});
  widget.resize(600, 900);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  const auto r_btn = scene_rect(host, kBtn);
  const auto r_tog = scene_rect(host, kToggle);
  const auto r_prg = scene_rect(host, kProg);
  const auto r_cb = scene_rect(host, kCb);
  const auto r_slh = scene_rect(host, kSlH);
  const auto r_slv = scene_rect(host, kSlV);
  const auto r_sel = scene_rect(host, kSel);
  const auto r_dp = scene_rect(host, kDp);
  const auto r_seg = scene_rect(host, kSeg);
  const auto r_cp = scene_rect(host, kCp);
  const auto r_tp = scene_rect(host, kTp);
  const auto r_stp = scene_rect(host, kStp);

  NV_CHECK(r_btn.width > 32.0f && approx(r_btn.height, NV_BUTTON_HEIGHT_PX[NV_BUTTON_SIZE_MD]));
  NV_CHECK(approx(r_tog.width, NV_TOGGLE_CAPSULE_WIDTH_PX) && approx(r_tog.height, NV_TOGGLE_CAPSULE_HEIGHT_PX));
  NV_CHECK(approx(r_prg.width, NV_PROGRESS_DEFAULT_WIDTH_PX) && approx(r_prg.height, NV_PROGRESS_DEFAULT_HEIGHT_PX));
  NV_CHECK(approx(r_cb.width, NV_CHECKBOX_BOX_SIZE_PX) && approx(r_cb.height, NV_CHECKBOX_BOX_SIZE_PX));
  NV_CHECK(approx(r_slh.width, NV_SLIDER_DEFAULT_LENGTH_PX) && approx(r_slh.height, NV_SLIDER_THICKNESS_PX));
  NV_CHECK(approx(r_slv.width, NV_SLIDER_THICKNESS_PX) && approx(r_slv.height, NV_SLIDER_DEFAULT_LENGTH_PX));
  // Native toolkit-sized trigger: `QtWidgetSelectComponent` probes a real `QComboBox`
  // (`AdjustToContents`) fitting every option label, floored at `NV_SELECT_MIN_WIDTH_PX`.
  QComboBox sel_probe;
  sel_probe.setSizeAdjustPolicy(QComboBox::AdjustToContents);
  sel_probe.addItem(QStringLiteral("Alpha"));
  sel_probe.addItem(QStringLiteral("Beta"));
  const QSize sel_hint = sel_probe.sizeHint();
  const float expected_sel_w =
      std::max(static_cast<float>(sel_hint.width()), static_cast<float>(NV_SELECT_MIN_WIDTH_PX));
  const float expected_sel_h = static_cast<float>(sel_hint.height());
  NV_CHECK(approx(r_sel.width, expected_sel_w) && r_sel.width < 140.0f && approx(r_sel.height, expected_sel_h));
  NV_CHECK(approx(r_dp.width, NV_DATE_PICKER_DEFAULT_WIDTH_PX) &&
           approx(r_dp.height, NV_DATE_PICKER_DEFAULT_HEIGHT_PX));
  // Native toolkit-sized segmented control: `QtWidgetSegmentedControlComponent` probes the live
  // styled checked `QPushButton` plus inner inset + 1px track border.
  QWidget* seg_widget = widget.nativeWidgetForNodeId(kSeg);
  NV_CHECK(seg_widget != nullptr);
  int max_btn_w = 0, max_btn_h = 0;
  for (QPushButton* b : seg_widget->findChildren<QPushButton*>()) {
    const QSize sh = b->sizeHint();
    max_btn_w = std::max(max_btn_w, sh.width());
    max_btn_h = std::max(max_btn_h, sh.height());
  }
  const float seg_inset = 2.0f * static_cast<float>(NV_SEGMENTED_CONTROL_INNER_INSET_PX + 1u);
  const float seg_min3 =
      static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX * 3u + NV_SEGMENTED_CONTROL_INNER_INSET_PX * 2u);
  const float expected_seg_w =
      seg_inset + 3.0f * std::max(static_cast<float>(max_btn_w), static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX));
  const float expected_seg_h = seg_inset + static_cast<float>(max_btn_h);
  NV_CHECK(r_seg.width >= seg_min3 - 0.5f && approx(r_seg.width, expected_seg_w, 4.0) &&
           max_btn_h > 0 && approx(r_seg.height, expected_seg_h));
  NV_CHECK(approx(r_cp.width, NV_COLOR_PICKER_DEFAULT_WIDTH_PX) &&
           approx(r_cp.height, NV_COLOR_PICKER_DEFAULT_HEIGHT_PX));
  NV_CHECK(approx(r_tp.width, NV_TIME_PICKER_DEFAULT_WIDTH_PX) &&
           approx(r_tp.height, NV_TIME_PICKER_DEFAULT_HEIGHT_PX));
  NV_CHECK(approx(r_stp.width, NV_STEPPER_DEFAULT_WIDTH_PX) && approx(r_stp.height, NV_STEPPER_DEFAULT_HEIGHT_PX));

  // Wide-label SegmentedControl option update triggers automatic relayout; empty options shrink to 1-segment floor.
  const std::array<nv::segmented_control::SegmentOptionView, 3> wide_opts{{
      {"a", "Quarterly Forecast", false},
      {"b", "Annual Overview", false},
      {"c", "Custom Range", false},
  }};
  w.define_resource(kSegRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(wide_opts));
  (void)w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, "Quarterly Forecast\nAnnual Overview\nCustom Range");
  flush(host);
  NV_CHECK(scene_rect(host, kSeg).width > seg_min3 + 40.0f);

  const std::array<nv::segmented_control::SegmentOptionView, 0> empty_opts{};
  w.define_resource(kSegRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(empty_opts));
  (void)w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, "");
  flush(host);
  const float seg_min1 = static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX +
                                            (NV_SEGMENTED_CONTROL_INNER_INSET_PX + 1u) * 2u);
  NV_CHECK(approx(scene_rect(host, kSeg).width, seg_min1));

  // Visual-child deferral: adding a visible 12x12 child defers `measure_leaf` to children.
  w.create(kChild);
  size_node(w, kChild, 12.0f, 12.0f);
  const uint32_t cp_kids[] = {kChild};
  w.set_children(kCp, cp_kids);
  flush(host);
  const auto r_cp_deferred = scene_rect(host, kCp);
  NV_CHECK(approx(r_cp_deferred.width, 12.0f) && approx(r_cp_deferred.height, 12.0f));
}

void test_qt_widget_owns_native_pointer_and_top_layer() {
  constexpr uint32_t kBox = 2u, kCp = 3u, kSeg = 4u, kSl = 5u, kSlDeg = 6u, kPop = 7u, kChild = 8u, kPopCp = 9u,
                     kTp = 10u, kStp = 11u;
  constexpr uint32_t kSegRes = 92u;
  const std::array<nv::segmented_control::SegmentOptionView, 2> seg_opts{{{"a", "A", false}, {"b", "B", false}}};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START);

  for (uint32_t id : {kBox, kCp, kSeg, kSl, kSlDeg, kTp, kStp, kPop, kPopCp}) {
    w.create(id);
    if (id != kPop) {
      subscribe(w, id,
                {NV_INTERACTION_EVENT_POINTER_DOWN, NV_INTERACTION_EVENT_POINTER_MOVE, NV_INTERACTION_EVENT_POINTER_UP,
                 NV_INTERACTION_EVENT_PRESS});
    }
  }
  size_node(w, kBox, 80.0f, 30.0f);
  w.set(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(37, 99, 235));
  (void)w.set_str(kCp, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "cp_anchor");
  w.define_resource(kSegRes, nv::segmented_control::kSegmentedOptionsKind,
                    nv::segmented_control::encode_segmented_options_bytes(seg_opts));
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, kSegRes);
  (void)w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, "Day\nWeek\nMonth");
  w.set(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 0u);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 50.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 0.0f);
  w.set_f32(kSl, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 100.0f);
  w.set_f32(kSlDeg, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_VALUE, 10.0f);
  w.set_f32(kSlDeg, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MIN, 10.0f);
  w.set_f32(kSlDeg, NV_TABLE_SLIDER_DESC, NV_TABLE_SLIDER_MAX, 10.0f);
  w.set(kTp, NV_TABLE_TIME_PICKER_DESC, NV_TABLE_TIME_PICKER_VALUE, 52200u);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_VALUE, 5.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MIN, 0.0f);
  w.set_f32(kStp, NV_TABLE_STEPPER_DESC, NV_TABLE_STEPPER_MAX, 10.0f);

  w.set(kPop, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(300.0f));
  w.set(kPop, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(10.0f));
  size_node(w, kPop, 100.0f, 40.0f);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_POPOVER);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, 0u);
  w.set(kPopCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(16, 185, 129));
  const uint32_t pop_kids[] = {kPopCp};
  w.set_children(kPop, pop_kids);

  const uint32_t kids[] = {kBox, kCp, kSeg, kSl, kSlDeg, kTp, kStp, kPop};
  w.set_children(1u, kids);

  NvQtWidget widget(QtHostConfig{.surface_id = 1u, .width = 500.0f, .height = 500.0f});
  widget.resize(500, 500);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto& impl = static_cast<NvQtWidget::Impl&>(host);

  const auto sample_at = [&](NvInteractionEvent kind, uint32_t id, uint8_t button = 0u, uint16_t buttons = 1u,
                             const QWidget* target = nullptr, bool use_node_widget = true) -> uint32_t {
    const NvLayoutRect r = scene_rect(host, id);
    return impl.dispatch_raw_pointer(kind, r.x + r.width * 0.5f, r.y + r.height * 0.5f, 1u, NV_POINTER_TYPE_MOUSE,
                                     button, buttons, nullptr, 0u,
                                     use_node_widget ? widget.nativeWidgetForNodeId(id) : target);
  };
  const auto press_at = [&](uint32_t id, uint8_t button = 0u) -> uint32_t {
    return sample_at(NV_INTERACTION_EVENT_POINTER_DOWN, id, button, button == 0u ? 1u : 2u);
  };

  // Plain box receives primary PointerDown; enabled ColorPicker/SegmentedControl/Slider suppress DOWN+MOVE+UP+PRESS.
  size_t mark = app.events.size();
  (void)press_at(kBox, 0u);
  NV_CHECK(count_pointer_down(app.events, mark, kBox) == 1u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kBox, 0u, 0u);

  // `content_root_` target falls back to `hit_test_painted` cleanly.
  const NvLayoutRect cp_rect0 = scene_rect(host, kCp);
  NV_CHECK(impl.owns_native_pointer_at(cp_rect0.x + cp_rect0.width * 0.5f, cp_rect0.y + cp_rect0.height * 0.5f,
                                       impl.content_root_));

  for (uint32_t id : {kCp, kSeg, kSl, kTp, kStp}) {
    mark = app.events.size();
    NV_CHECK(press_at(id, 0u) == 0u);
    NV_CHECK(sample_at(NV_INTERACTION_EVENT_POINTER_MOVE, id, 0u, 1u) == 0u);
    NV_CHECK(sample_at(NV_INTERACTION_EVENT_POINTER_UP, id, 0u, 0u) == 0u);
    NV_CHECK(!impl.consume_raw_pointer_release());
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_DOWN) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_MOVE) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_UP) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_PRESS) == 0u);

    // Real QMouseEvent press/release routed through PressFilter on the native child widget is also suppressed.
    QWidget* native_w = widget.nativeWidgetForNodeId(id);
    NV_CHECK(native_w != nullptr);
    const QPointF center(native_w->width() * 0.5, native_w->height() * 0.5);
    QMouseEvent press(QEvent::MouseButtonPress, center, native_w->mapToGlobal(center), Qt::LeftButton, Qt::LeftButton,
                      Qt::NoModifier);
    QApplication::sendEvent(native_w, &press);
    QMouseEvent rel(QEvent::MouseButtonRelease, center, native_w->mapToGlobal(center), Qt::LeftButton, Qt::NoButton,
                    Qt::NoModifier);
    QApplication::sendEvent(native_w, &rel);
    NV_CHECK(count_pointer_down(app.events, mark, id) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_UP) == 0u);
  }

  // Secondary button and degenerate slider are NOT suppressed.
  mark = app.events.size();
  (void)press_at(kCp, 2u);
  NV_CHECK(count_pointer_down(app.events, mark, kCp) == 1u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kCp, 2u, 0u);

  mark = app.events.size();
  (void)press_at(kSlDeg, 0u);
  NV_CHECK(count_pointer_down(app.events, mark, kSlDeg) == 1u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kSlDeg, 0u, 0u);

  // Disabled control does NOT claim native pointer ownership.
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_DISABLED, true);
  flush(host);
  const NvLayoutRect cp_r = scene_rect(host, kCp);
  NV_CHECK(!impl.owns_native_pointer_at(cp_r.x + 5.0f, cp_r.y + 5.0f, widget.nativeWidgetForNodeId(kCp)));
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_DISABLED, false);
  flush(host);

  // Visual-child container does NOT suppress fallback PointerDown.
  w.create(kChild);
  size_node(w, kChild, 40.0f, 30.0f);
  const uint32_t cp_kids[] = {kChild};
  w.set_children(kCp, cp_kids);
  flush(host);
  mark = app.events.size();
  (void)press_at(kCp, 0u);
  NV_CHECK(count_pointer_down(app.events, mark, kCp) == 1u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kCp, 0u, 0u);
  const uint32_t empty_kids[1] = {0u};
  w.set_children(kCp, std::span<const uint32_t>(empty_kids, 0u));
  flush(host);

  // Open light-dismiss popover anchored to kCp: pressing inside kPopCp OR on anchor kCp (even with null target_widget) does NOT dismiss.
  (void)w.set_str(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_ANCHOR_ID, "cp_anchor");
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(host);
  app.events.clear();
  const NvLayoutRect pop_r = overlay_rect(host, kPop);
  NV_CHECK(impl.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, pop_r.x + 10.0f, pop_r.y + 10.0f, 1u,
                                     NV_POINTER_TYPE_MOUSE, 0u, 1u, nullptr, 0u, nullptr) == 0u);
  NV_CHECK(app.close_count(kPop) == 0u);
  NV_CHECK(count_pointer_down(app.events, 0u, kPopCp) == 0u);
  (void)impl.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_UP, pop_r.x + 10.0f, pop_r.y + 10.0f, 1u,
                                  NV_POINTER_TYPE_MOUSE, 0u, 0u, nullptr, 0u, nullptr);
  NV_CHECK(sample_at(NV_INTERACTION_EVENT_POINTER_DOWN, kCp, 0u, 1u, nullptr, false) == 0u);
  NV_CHECK(app.close_count(kPop) == 0u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kCp, 0u, 0u, nullptr, false);

  // Pressing an unrelated outside native control (kSeg) STILL light-dismisses popover while suppressing PointerDown.
  NV_CHECK(press_at(kSeg, 0u) == 0u);
  NV_CHECK(app.close_count(kPop) == 1u);
  NV_CHECK(count_pointer_down(app.events, 0u, kSeg) == 0u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kSeg, 0u, 0u);

  // Open modal overlay: pressing ColorPicker returns NV_POINTER_OUTCOME_MODAL_BARRIER.
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_MODAL);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS,
        NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_BACKDROP_SCRIM | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(host);
  NV_CHECK((press_at(kCp, 0u) & NV_POINTER_OUTCOME_MODAL_BARRIER) != 0u);
  spin();
}

void test_qt_widget_live_kitchen_sink_forms_native_controls() {
  const char* path = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
  if (path == nullptr || *path == '\0') return;

  NvQtWidget widget(QtHostConfig{.surface_id = 1u, .width = 1280.0f, .height = 4500.0f});
  widget.resize(1280, 4500);
  widget.show();
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  h::ModuleError err = h::ModuleError::None;
  std::string msg;
  NV_CHECK(host.load_dylib(path, &err, &msg) && err == h::ModuleError::None);

  NvMapEntry prop{};
  prop.key = NvStrSlice{reinterpret_cast<const uint8_t*>("section"), 7u};
  prop.value.tag = NV_VAL_STR;
  prop.value.data.str_val = NvStrSlice{reinterpret_cast<const uint8_t*>("forms"), 5u};
  NV_CHECK(host.session().runtime().set_props(&prop, 1u) == NV_RUNTIME_OK);
  (void)host.pump();

  const std::array<uint64_t, 9> control_keys = {
      NV_TABLE_BUTTON_KEY, NV_TABLE_TOGGLE_KEY,         NV_TABLE_PROGRESS_KEY,
      NV_TABLE_CHECKBOX_KEY, NV_TABLE_SLIDER_KEY,       NV_TABLE_SELECT_KEY,
      NV_TABLE_DATE_PICKER_KEY, NV_TABLE_SEGMENTED_CONTROL_KEY, NV_TABLE_COLOR_PICKER_KEY,
  };
  uint32_t cp_node_id = 0u;
  NvLayoutRect cp_rect{};
  {
    auto guard = host.session().runtime().acquire_scene();
    NV_CHECK(guard.has_value());
    const h::SceneReader& reader = guard->reader();
    for (uint64_t key : control_keys) {
      const auto tbl = reader.find_table(h::Key64{key});
      NV_CHECK(tbl.has_value());
      size_t visible_measured = 0u;
      for (uint32_t r = 0u; r < tbl->row_count(); ++r) {
        const auto owner = tbl->owner(r);
        if (!owner.has_value() || *owner >= reader.node_capacity() || reader.box_kind(*owner) == NV_BOX_KIND_NONE) {
          continue;
        }
        const uint32_t idx = *owner;
        const NvLayoutRect* rect_ptr = reader.rect(idx);
        NV_CHECK(rect_ptr != nullptr && rect_ptr->width > 0.0f && rect_ptr->height > 0.0f);
        const NvLayoutRect rect = *rect_ptr;
        ++visible_measured;
        if (key == NV_TABLE_COLOR_PICKER_KEY && cp_node_id == 0u) {
          cp_node_id = reader.node_id(idx);
          cp_rect = rect;
        }
      }
      NV_CHECK(visible_measured >= 1u);
    }
  }
  NV_CHECK(cp_node_id != 0u);

  const auto find_status = [&]() -> std::string {
    std::string out;
    const auto walk = [&](auto& self, QObject* o) -> void {
      if (o == nullptr || !out.empty()) return;
      if (auto* f = dynamic_cast<NvQtNodeWidget*>(o); f != nullptr && f->content() == NodeContent::Text) {
        const std::string t = f->text().toStdString();
        if (t.find("presses=") != std::string::npos && t.find("color=") != std::string::npos) {
          out = t;
          return;
        }
      }
      for (QObject* c : o->children()) self(self, c);
    };
    walk(walk, &widget);
    return out;
  };
  const std::string status_before = find_status();
  NV_CHECK(!status_before.empty());
  auto& impl = static_cast<NvQtWidget::Impl&>(host);
  const float cx = cp_rect.x + cp_rect.width * 0.5f;
  const float cy = cp_rect.y + cp_rect.height * 0.5f;
  NV_CHECK(impl.owns_native_pointer_at(cx, cy, widget.nativeWidgetForNodeId(cp_node_id)));
  (void)impl.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, cx, cy, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u, nullptr,
                                  0u, widget.nativeWidgetForNodeId(cp_node_id));
  (void)impl.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_UP, cx, cy, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u, nullptr,
                                  0u, widget.nativeWidgetForNodeId(cp_node_id));
  NV_CHECK(find_status() == status_before);
  spin();
}

}  // namespace
#endif

void nv_test_qt_leaf_measure_pointer_parity() {
#if NV_MOD_BUTTON && NV_MOD_TOGGLE && NV_MOD_PROGRESS && NV_MOD_CHECKBOX && NV_MOD_SLIDER && NV_MOD_SELECT && \
    NV_MOD_DATE_PICKER && NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER && NV_MOD_TIME_PICKER && NV_MOD_STEPPER
  test_qt_widget_all_eleven_controls_intrinsic_sizing();
  test_qt_widget_owns_native_pointer_and_top_layer();
  test_qt_widget_live_kitchen_sink_forms_native_controls();
#endif
}
