// GTK4 Item 1+2 parity tests: `set_leaf_measurer` intrinsic sizing for all 11 native controls,
// `owns_native_pointer` primary `POINTER_DOWN` suppression (preserving top-layer light-dismiss &
// modal barriers), and live Kitchen Sink Forms cdylib verification.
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

#include <array>
#include <cstdlib>
#include <string>
#include <string_view>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

NvLayoutRect scene_rect(NvGtkHost& host, uint32_t node_id) {
  auto guard = host.session().runtime().acquire_scene();
  NV_CHECK(guard.has_value());
  const uint32_t idx = h::node_index(node_id);
  NV_CHECK(idx < guard->reader().node_capacity());
  const NvLayoutRect* r = guard->reader().rect(idx);
  NV_CHECK(r != nullptr);
  return *r;
}

NvLayoutRect overlay_rect(NvGtkHost& host, uint32_t node_id) {
  auto guard = host.session().runtime().acquire_scene();
  NV_CHECK(guard.has_value());
  for (const NvOverlayItem& ov : guard->reader().overlays()) {
    if (ov.node_id == node_id) return NvLayoutRect{ov.x, ov.y, ov.width, ov.height};
  }
  NV_CHECK(false);
  return NvLayoutRect{};
}

size_t count_pointer_event(const std::vector<h::testing::RecordedEvent>& evs, size_t from, uint32_t node_id,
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

size_t count_pointer_down(const std::vector<h::testing::RecordedEvent>& evs, size_t from, uint32_t node_id) {
  return count_pointer_event(evs, from, node_id, NV_INTERACTION_EVENT_POINTER_DOWN);
}

void test_gtk_all_eleven_controls_intrinsic_sizing() {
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

  NvGtkHost host(GtkHostConfig{.surface_id = 1u, .width = 600.0f, .height = 900.0f});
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
  // Content-sized trigger: "Alpha" + padding, chevron and gap, not a fixed box.
  NV_CHECK(r_sel.width >= NV_SELECT_MIN_WIDTH_PX - 0.5f && r_sel.width < 140.0f && approx(r_sel.height, NV_SELECT_DEFAULT_HEIGHT_PX));
  NV_CHECK(approx(r_dp.width, NV_DATE_PICKER_DEFAULT_WIDTH_PX) &&
           approx(r_dp.height, NV_DATE_PICKER_DEFAULT_HEIGHT_PX));
  const float seg_min3 =
      static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX * 3u + NV_SEGMENTED_CONTROL_INNER_INSET_PX * 2u);
  NV_CHECK(r_seg.width >= seg_min3 - 0.5f && approx(r_seg.height, NV_SEGMENTED_CONTROL_DEFAULT_HEIGHT_PX));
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
  const float seg_min1 =
      static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX + NV_SEGMENTED_CONTROL_INNER_INSET_PX * 2u);
  NV_CHECK(approx(scene_rect(host, kSeg).width, seg_min1));

  // Visual-child deferral: adding a visible 12x12 child defers `measure_leaf` to Taffy children.
  w.create(kChild);
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(12.0f));
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(12.0f));
  const uint32_t cp_kids[] = {kChild};
  w.set_children(kCp, cp_kids);
  flush(host);
  const auto r_cp_deferred = scene_rect(host, kCp);
  NV_CHECK(approx(r_cp_deferred.width, 12.0f) && approx(r_cp_deferred.height, 12.0f));
}

void test_gtk_owns_native_pointer_and_top_layer() {
  constexpr uint32_t kBox = 2u, kCp = 3u, kSeg = 4u, kSl = 5u, kSlDeg = 6u, kPop = 7u, kChild = 8u, kPopCp = 9u,
                     kTp = 10u, kStp = 11u;
  constexpr uint32_t kSegRes = 92u;
  const std::array<nv::segmented_control::SegmentOptionView, 2> seg_opts{{{"a", "A", false}, {"b", "B", false}}};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START);

  const uint32_t ptr_bits = h::event_set_bit(NV_INTERACTION_EVENT_POINTER_DOWN) |
                            h::event_set_bit(NV_INTERACTION_EVENT_POINTER_MOVE) |
                            h::event_set_bit(NV_INTERACTION_EVENT_POINTER_UP) |
                            h::event_set_bit(NV_INTERACTION_EVENT_PRESS);
  for (uint32_t id : {kBox, kCp, kSeg, kSl, kSlDeg, kTp, kStp, kPop, kPopCp}) {
    w.create(id);
    if (id != kPop) w.set_events(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD, ptr_bits);
  }
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(80.0f));
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(30.0f));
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

  // Top-layer popover placed to the right (x=300..400), hosting a native ColorPicker child.
  w.set(kPop, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(300.0f));
  w.set(kPop, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(10.0f));
  w.set(kPop, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(100.0f));
  w.set(kPop, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(40.0f));
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_POPOVER);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, 0u);
  w.set(kPopCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(16, 185, 129));
  const uint32_t pop_kids[] = {kPopCp};
  w.set_children(kPop, pop_kids);

  const uint32_t kids[] = {kBox, kCp, kSeg, kSl, kSlDeg, kTp, kStp, kPop};
  w.set_children(1u, kids);

  NvGtkHost host(GtkHostConfig{.surface_id = 1u, .width = 500.0f, .height = 500.0f});
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  const auto sample_at = [&](NvInteractionEvent kind, uint32_t id, uint8_t button = 0u, uint16_t buttons = 1u) {
    const NvLayoutRect r = scene_rect(host, id);
    return host.dispatch_raw_pointer(kind, r.x + r.width * 0.5f, r.y + r.height * 0.5f, 1u, NV_POINTER_TYPE_MOUSE,
                                     button, buttons, nullptr, 0u);
  };
  const auto press_at = [&](uint32_t id, uint8_t button = 0u) -> uint32_t {
    return sample_at(NV_INTERACTION_EVENT_POINTER_DOWN, id, button, button == 0u ? 1u : 2u);
  };

  // Plain box receives primary PointerDown; enabled ColorPicker/SegmentedControl/Slider suppress DOWN+MOVE+UP+PRESS.
  size_t mark = app.events.size();
  (void)press_at(kBox);
  NV_CHECK(count_pointer_down(app.events, mark, kBox) == 1u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kBox, 0u, 0u);

  for (uint32_t id : {kCp, kSeg, kSl, kTp, kStp}) {
    mark = app.events.size();
    NV_CHECK(press_at(id, 0u) == 0u);
    NV_CHECK(sample_at(NV_INTERACTION_EVENT_POINTER_MOVE, id, 0u, 1u) == 0u);
    NV_CHECK(sample_at(NV_INTERACTION_EVENT_POINTER_UP, id, 0u, 0u) == 0u);
    NV_CHECK(!host.consume_raw_pointer_release());
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_DOWN) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_MOVE) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_UP) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_PRESS) == 0u);
  }

  // Out-of-band release recovery (e.g. native modal color dialog eats mouse-up): next hover move with buttons==0 works.
  NV_CHECK(press_at(kCp, 0u) == 0u);
  mark = app.events.size();
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_MOVE, kBox, 0u, 0u);
  NV_CHECK(count_pointer_event(app.events, mark, kBox, NV_INTERACTION_EVENT_POINTER_MOVE) == 1u);

  // Secondary button is NOT suppressed; degenerate slider (min == max) is NOT suppressed.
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
  NV_CHECK(!host.owns_native_pointer_at(scene_rect(host, kCp).x + 5.0f, scene_rect(host, kCp).y + 5.0f));
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_DISABLED, false);
  flush(host);

  // Visual-child container does NOT suppress fallback PointerDown.
  w.create(kChild);
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(40.0f));
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(30.0f));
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

  // Open light-dismiss popover anchored to kCp: pressing inside kPopCp OR on anchor kCp does NOT dismiss it.
  (void)w.set_str(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_ANCHOR_ID, "cp_anchor");
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(host);
  app.events.clear();
  const NvLayoutRect pop_r = overlay_rect(host, kPop);
  NV_CHECK(host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, pop_r.x + 10.0f, pop_r.y + 10.0f, 1u,
                                     NV_POINTER_TYPE_MOUSE, 0u, 1u, nullptr, 0u) == 0u);
  NV_CHECK(app.close_count(kPop) == 0u);
  NV_CHECK(count_pointer_down(app.events, 0u, kPopCp) == 0u);
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_UP, pop_r.x + 10.0f, pop_r.y + 10.0f, 1u,
                                  NV_POINTER_TYPE_MOUSE, 0u, 0u, nullptr, 0u);
  NV_CHECK(press_at(kCp, 0u) == 0u);
  NV_CHECK(app.close_count(kPop) == 0u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kCp, 0u, 0u);

  // Pressing an unrelated outside native control (kSeg) STILL light-dismisses the popover while suppressing PointerDown.
  NV_CHECK(press_at(kSeg, 0u) == 0u);
  NV_CHECK(app.close_count(kPop) == 1u);
  NV_CHECK(count_pointer_down(app.events, 0u, kSeg) == 0u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kSeg, 0u, 0u);

  // Open modal overlay: pressing ColorPicker returns NV_POINTER_OUTCOME_MODAL_BARRIER.
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_MODAL);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS,
        NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_BACKDROP_SCRIM | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(host);
  const uint32_t modal_out = press_at(kCp, 0u);
  NV_CHECK((modal_out & NV_POINTER_OUTCOME_MODAL_BARRIER) != 0u);
}

void test_gtk_live_kitchen_sink_forms_native_controls() {
  const char* path = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
  if (path == nullptr || *path == '\0') return;

  NvGtkHost host(GtkHostConfig{.surface_id = 1u, .width = 1280.0f, .height = 4500.0f});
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
  NvLayoutRect color_picker_rect{};
  bool found_cp = false;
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
        const NvLayoutRect* rect_ptr = reader.rect(*owner);
        NV_CHECK(rect_ptr != nullptr && rect_ptr->width > 0.0f && rect_ptr->height > 0.0f);
        const NvLayoutRect rect = *rect_ptr;
        ++visible_measured;
        if (key == NV_TABLE_COLOR_PICKER_KEY && !found_cp) {
          color_picker_rect = rect;
          found_cp = true;
        }
      }
      NV_CHECK(visible_measured >= 1u);
    }
  }
  NV_CHECK(found_cp);

  // Verify live Kitchen Sink ColorPicker owns primary pointer (no fallback hue shift on raw press).
  const auto find_status = [&]() -> std::string {
    std::string out;
    const auto walk = [&](auto& self, GtkWidget* w) -> void {
      if (w == nullptr || !out.empty()) return;
      if (GTK_IS_LABEL(w)) {
        const std::string t = label_text(w);
        if (t.find("presses=") != std::string::npos && t.find("color=") != std::string::npos) {
          out = t;
          return;
        }
      }
      for (GtkWidget* c = gtk_widget_get_first_child(w); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
        self(self, c);
      }
    };
    walk(walk, host.root_widget());
    return out;
  };
  const std::string status_before = find_status();
  NV_CHECK(!status_before.empty());
  const float cx = color_picker_rect.x + color_picker_rect.width * 0.5f;
  const float cy = color_picker_rect.y + color_picker_rect.height * 0.5f;
  NV_CHECK(host.owns_native_pointer_at(cx, cy));
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, cx, cy, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u, nullptr,
                                  0u);
  (void)host.dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_UP, cx, cy, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u, nullptr,
                                  0u);
  NV_CHECK(find_status() == status_before);
}

}  // namespace
#endif

void nv_test_gtk_leaf_measure_pointer_parity() {
#if NV_MOD_BUTTON && NV_MOD_TOGGLE && NV_MOD_PROGRESS && NV_MOD_CHECKBOX && NV_MOD_SLIDER && NV_MOD_SELECT && \
    NV_MOD_DATE_PICKER && NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER && NV_MOD_TIME_PICKER && NV_MOD_STEPPER
  test_gtk_all_eleven_controls_intrinsic_sizing();
  test_gtk_owns_native_pointer_and_top_layer();
  test_gtk_live_kitchen_sink_forms_native_controls();
#endif
}
