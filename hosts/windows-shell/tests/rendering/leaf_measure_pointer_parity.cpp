// Windows (Win32 + D2D) Item 1+2 parity tests: `set_leaf_measurer` intrinsic sizing for all 11
// native controls (both bundled Native+D2D and D2D-only paint plugins), `owns_native_pointer`
// primary `POINTER_DOWN` suppression (preserving top-layer light-dismiss & modal barriers), and
// live Kitchen Sink Forms cdylib verification.
#include "../helpers.hpp"
#include "nv_host_modules.generated.h"

#if NV_MOD_BUTTON && NV_MOD_TOGGLE && NV_MOD_PROGRESS && NV_MOD_CHECKBOX && NV_MOD_SLIDER && NV_MOD_SELECT && \
    NV_MOD_DATE_PICKER && NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER && NV_MOD_TIME_PICKER && NV_MOD_STEPPER
#include <nv/button/nv_button_policy.generated.h>
#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/windows/component.hpp>
#include <nv/checkbox/nv_checkbox_policy.generated.h>
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/checkbox/windows/component.hpp>
#include <nv/color_picker/nv_color_picker_policy.generated.h>
#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/windows/component.hpp>
#include <nv/date_picker/nv_date_picker_policy.generated.h>
#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/windows/component.hpp>
#include <nv/progress/nv_progress_policy.generated.h>
#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/progress/windows/component.hpp>
#include <nv/segmented_control/nv_segmented_control_policy.generated.h>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>
#include <nv/segmented_control/windows/component.hpp>
#include <nv/select/nv_select_policy.generated.h>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>
#include <nv/select/windows/component.hpp>
#include <nv/slider/nv_slider_policy.generated.h>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/windows/component.hpp>
#include <nv/stepper/nv_stepper_policy.generated.h>
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/stepper/windows/component.hpp>
#include <nv/time_picker/nv_time_picker_policy.generated.h>
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/windows/component.hpp>
#include <nv/toggle/nv_toggle_policy.generated.h>
#include <nv/toggle/nv_toggle_tables.generated.h>
#include <nv/toggle/windows/component.hpp>

#include <nv/host/detail/runtime_scene_guard.hpp>

#include <array>
#include <cstdlib>
#include <string>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

NvLayoutRect scene_rect(NvWinHost& host, uint32_t node_id) {
  auto guard = host.session().runtime().acquire_scene();
  NV_CHECK(guard.has_value());
  const uint32_t idx = h::node_index(node_id);
  NV_CHECK(idx < guard->reader().node_capacity());
  const NvLayoutRect* r = guard->reader().rect(idx);
  NV_CHECK(r != nullptr);
  return *r;
}

NvLayoutRect overlay_rect(NvWinHost& host, uint32_t node_id) {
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

void build_eleven_controls_scene(h::Nv02Writer& w) {
  constexpr uint32_t kBtn = 2u, kToggle = 3u, kProg = 4u, kCb = 5u, kSlH = 6u, kSlV = 7u, kSel = 8u, kDp = 9u,
                     kSeg = 10u, kCp = 11u, kTp = 12u, kStp = 13u;
  constexpr uint32_t kSelRes = 90u, kSegRes = 91u;
  const std::array<nv::select::SelectOptionView, 2> sel_opts{{{"a", "Alpha", false}, {"b", "Beta", false}}};
  const std::array<nv::segmented_control::SegmentOptionView, 3> seg_opts{{
      {"d", "Day", false},
      {"w", "Week", false},
      {"m", "Month", false},
  }};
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
}

void assert_eleven_controls_measured(NvWinHost& host) {
  NV_CHECK(scene_rect(host, 2u).width > 32.0f &&
           approx(scene_rect(host, 2u).height, NV_BUTTON_HEIGHT_PX[NV_BUTTON_SIZE_MD]));
  NV_CHECK(approx(scene_rect(host, 3u).width, NV_TOGGLE_CAPSULE_WIDTH_PX) &&
           approx(scene_rect(host, 3u).height, NV_TOGGLE_CAPSULE_HEIGHT_PX));
  NV_CHECK(approx(scene_rect(host, 4u).width, NV_PROGRESS_DEFAULT_WIDTH_PX) &&
           approx(scene_rect(host, 4u).height, NV_PROGRESS_DEFAULT_HEIGHT_PX));
  NV_CHECK(approx(scene_rect(host, 5u).width, NV_CHECKBOX_BOX_SIZE_PX) &&
           approx(scene_rect(host, 5u).height, NV_CHECKBOX_BOX_SIZE_PX));
  NV_CHECK(approx(scene_rect(host, 6u).width, NV_SLIDER_DEFAULT_LENGTH_PX) &&
           approx(scene_rect(host, 6u).height, NV_SLIDER_THICKNESS_PX));
  NV_CHECK(approx(scene_rect(host, 7u).width, NV_SLIDER_THICKNESS_PX) &&
           approx(scene_rect(host, 7u).height, NV_SLIDER_DEFAULT_LENGTH_PX));
  // Content-sized trigger: "Alpha" + padding, chevron and gap, not a fixed box.
  NV_CHECK(scene_rect(host, 8u).width >= NV_SELECT_MIN_WIDTH_PX - 0.5f && scene_rect(host, 8u).width < 140.0f &&
           approx(scene_rect(host, 8u).height, NV_SELECT_DEFAULT_HEIGHT_PX));
  NV_CHECK(approx(scene_rect(host, 9u).width, NV_DATE_PICKER_DEFAULT_WIDTH_PX) &&
           approx(scene_rect(host, 9u).height, NV_DATE_PICKER_DEFAULT_HEIGHT_PX));
  const float seg_min3 =
      static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX * 3u + NV_SEGMENTED_CONTROL_INNER_INSET_PX * 2u);
  NV_CHECK(scene_rect(host, 10u).width >= seg_min3 - 0.5f &&
           approx(scene_rect(host, 10u).height, NV_SEGMENTED_CONTROL_DEFAULT_HEIGHT_PX));
  NV_CHECK(approx(scene_rect(host, 11u).width, NV_COLOR_PICKER_DEFAULT_WIDTH_PX) &&
           approx(scene_rect(host, 11u).height, NV_COLOR_PICKER_DEFAULT_HEIGHT_PX));
  NV_CHECK(approx(scene_rect(host, 12u).width, NV_TIME_PICKER_DEFAULT_WIDTH_PX) &&
           approx(scene_rect(host, 12u).height, NV_TIME_PICKER_DEFAULT_HEIGHT_PX));
  NV_CHECK(approx(scene_rect(host, 13u).width, NV_STEPPER_DEFAULT_WIDTH_PX) &&
           approx(scene_rect(host, 13u).height, NV_STEPPER_DEFAULT_HEIGHT_PX));
}

void assert_segmented_dynamic_relayout(h::Nv02Writer& w, NvWinHost& host) {
  constexpr uint32_t kSeg = 10u, kSegRes = 91u;
  const float seg_min3 =
      static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX * 3u + NV_SEGMENTED_CONTROL_INNER_INSET_PX * 2u);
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
}

void test_win_all_eleven_controls_intrinsic_sizing() {
  // 1. Full bundled Native+D2D registration (`register_component_plugins`).
  {
    ScriptedApp app;
    build_eleven_controls_scene(app.w);
    const auto host_owner = make_host(WinHostConfig{.width = 600.0f, .height = 900.0f});
    NvWinHost& host = *host_owner;
    nv::host_modules::register_component_plugins(host);
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    assert_eleven_controls_measured(host);
    assert_segmented_dynamic_relayout(app.w, host);

    // Visual-child deferral: adding a visible 12x12 child defers `measure_leaf` to children.
    constexpr uint32_t kChild = 14u;
    app.w.create(kChild);
    sized(app.w, kChild, 12.0f, 12.0f);
    const uint32_t cp_kids[] = {kChild};
    app.w.set_children(11u, cp_kids);
    flush(host);
    NV_CHECK(approx(scene_rect(host, 11u).width, 12.0f) && approx(scene_rect(host, 11u).height, 12.0f));
  }

  // 2. D2D-only paint plugin registration (verifies every `D2D.cpp` leaf measurer standalone).
  {
    ScriptedApp app;
    build_eleven_controls_scene(app.w);
    const auto host_owner = make_host(WinHostConfig{.width = 600.0f, .height = 900.0f});
    NvWinHost& host = *host_owner;
    NV_CHECK(host.register_paint_component(nv::button_windows::make_button_component().paint));
    NV_CHECK(host.register_paint_component(nv::toggle_windows::make_toggle_component().paint));
    NV_CHECK(host.register_paint_component(nv::progress_windows::make_progress_component().paint));
    NV_CHECK(host.register_paint_component(nv::checkbox_windows::make_checkbox_component().paint));
    NV_CHECK(host.register_paint_component(nv::slider_windows::make_slider_component().paint));
    NV_CHECK(host.register_paint_component(nv::select_windows::make_select_component().paint));
    NV_CHECK(host.register_paint_component(nv::date_picker_windows::make_date_picker_component().paint));
    NV_CHECK(host.register_paint_component(nv::segmented_control_windows::make_segmented_control_component().paint));
    NV_CHECK(host.register_paint_component(nv::color_picker_windows::make_color_picker_component().paint));
    NV_CHECK(host.register_paint_component(nv::time_picker_windows::make_time_picker_component().paint));
    NV_CHECK(host.register_paint_component(nv::stepper_windows::make_stepper_component().paint));
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    assert_eleven_controls_measured(host);
    assert_segmented_dynamic_relayout(app.w, host);
  }
}

void test_win_owns_native_pointer_and_top_layer() {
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
      events(w, id,
             {NV_INTERACTION_EVENT_POINTER_DOWN, NV_INTERACTION_EVENT_POINTER_MOVE, NV_INTERACTION_EVENT_POINTER_UP,
              NV_INTERACTION_EVENT_PRESS});
    }
  }
  sized(w, kBox, 80.0f, 30.0f);
  w.set(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(37, 99, 235));
  (void)w.set_str(kCp, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "win_cp_anchor");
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
  sized(w, kPop, 100.0f, 40.0f);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_POPOVER);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, 0u);
  w.set(kPopCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(16, 185, 129));
  const uint32_t pop_kids[] = {kPopCp};
  w.set_children(kPop, pop_kids);

  const uint32_t kids[] = {kBox, kCp, kSeg, kSl, kSlDeg, kTp, kStp, kPop};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 500.0f, .height = 500.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  const auto sample_at = [&](NvInteractionEvent kind, uint32_t id, uint8_t button = 0u, uint16_t buttons = 1u) {
    const NvLayoutRect r = scene_rect(host, id);
    return host.pointer(kind, r.x + r.width * 0.5f, r.y + r.height * 0.5f, 1u, NV_POINTER_TYPE_MOUSE, button, buttons);
  };
  const auto press_at = [&](uint32_t id, uint8_t button = 0u) -> uint32_t {
    return sample_at(NV_INTERACTION_EVENT_POINTER_DOWN, id, button, button == 0u ? 1u : 2u);
  };

  // Headless D2D mode (`handle.hwnd == nullptr`): Windows native plugins do NOT claim pointer ownership,
  // preserving full core D2D interaction fallback.
  for (uint32_t id : {kCp, kSeg, kSl, kTp, kStp}) {
    const NvLayoutRect r = scene_rect(host, id);
    NV_CHECK(!host.visual_tree().owns_native_pointer_at(r.x + r.width * 0.5f, r.y + r.height * 0.5f));
    const size_t m0 = app.events.size();
    (void)press_at(id, 0u);
    NV_CHECK(count_pointer_down(app.events, m0, id) == 1u);
    (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, id, 0u, 0u);
  }

  // With a live child HWND attached, ColorPicker / SegmentedControl / Slider / TimePicker / Stepper own primary pointers.
  const auto attach_fake_hwnds = [&]() {
    int dummy = 0;
    const WinNativeViewHandle fake_hwnd{&dummy};
    for (uint32_t id : {kCp, kSeg, kSl, kSlDeg, kTp, kStp, kPopCp}) {
      host.visual_tree().set_native_view_handle(id, fake_hwnd);
    }
  };
  attach_fake_hwnds();

  size_t mark = app.events.size();
  (void)press_at(kBox, 0u);
  NV_CHECK(count_pointer_down(app.events, mark, kBox) == 1u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kBox, 0u, 0u);

  for (uint32_t id : {kCp, kSeg, kSl, kTp, kStp}) {
    mark = app.events.size();
    NV_CHECK(press_at(id, 0u) == 0u);
    NV_CHECK(sample_at(NV_INTERACTION_EVENT_POINTER_MOVE, id, 0u, 1u) == 0u);
    NV_CHECK(sample_at(NV_INTERACTION_EVENT_POINTER_UP, id, 0u, 0u) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_DOWN) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_MOVE) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_POINTER_UP) == 0u);
    NV_CHECK(count_pointer_event(app.events, mark, id, NV_INTERACTION_EVENT_PRESS) == 0u);
  }

  // Secondary button and degenerate slider are NOT suppressed even with an attached HWND.
  mark = app.events.size();
  (void)press_at(kCp, 2u);
  NV_CHECK(count_pointer_down(app.events, mark, kCp) == 1u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kCp, 2u, 0u);

  mark = app.events.size();
  (void)press_at(kSlDeg, 0u);
  NV_CHECK(count_pointer_down(app.events, mark, kSlDeg) == 1u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kSlDeg, 0u, 0u);

  // Disabled control does NOT claim native pointer ownership even with an attached HWND.
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_DISABLED, true);
  flush(host);
  attach_fake_hwnds();
  const NvLayoutRect cp_r = scene_rect(host, kCp);
  NV_CHECK(!host.visual_tree().owns_native_pointer_at(cp_r.x + 5.0f, cp_r.y + 5.0f));
  w.set_bool(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_DISABLED, false);
  flush(host);
  attach_fake_hwnds();

  // Visual-child container does NOT suppress fallback PointerDown.
  w.create(kChild);
  sized(w, kChild, 40.0f, 30.0f);
  const uint32_t cp_kids[] = {kChild};
  w.set_children(kCp, cp_kids);
  flush(host);
  attach_fake_hwnds();
  mark = app.events.size();
  (void)press_at(kCp, 0u);
  NV_CHECK(count_pointer_down(app.events, mark, kCp) == 1u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kCp, 0u, 0u);
  const uint32_t empty_kids[1] = {0u};
  w.set_children(kCp, std::span<const uint32_t>(empty_kids, 0u));
  flush(host);
  attach_fake_hwnds();

  // Open light-dismiss popover anchored to kCp: pressing inside kPopCp OR on anchor kCp does NOT dismiss.
  (void)w.set_str(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_ANCHOR_ID, "win_cp_anchor");
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(host);
  attach_fake_hwnds();
  app.events.clear();
  const NvLayoutRect pop_r = overlay_rect(host, kPop);
  NV_CHECK(host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, pop_r.x + 10.0f, pop_r.y + 10.0f, 1u, NV_POINTER_TYPE_MOUSE,
                        0u, 1u) == 0u);
  NV_CHECK(app.close_count(kPop) == 0u);
  NV_CHECK(count_pointer_down(app.events, 0u, kPopCp) == 0u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_UP, pop_r.x + 10.0f, pop_r.y + 10.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u,
                     0u);
  NV_CHECK(press_at(kCp, 0u) == 0u);
  NV_CHECK(app.close_count(kPop) == 0u);
  (void)sample_at(NV_INTERACTION_EVENT_POINTER_UP, kCp, 0u, 0u);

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
  attach_fake_hwnds();
  NV_CHECK((press_at(kCp, 0u) & NV_POINTER_OUTCOME_MODAL_BARRIER) != 0u);
}

void test_win_live_kitchen_sink_forms_native_controls() {
  std::string path_str;
#ifdef _MSC_VER
  {
    char* raw = nullptr;
    size_t len = 0u;
    if (_dupenv_s(&raw, &len, "NV_TEST_KITCHEN_SINK_DYLIB") == 0 && raw != nullptr) {
      path_str.assign(raw);
      std::free(raw);
    }
  }
#else
  if (const char* raw = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB"); raw != nullptr) path_str.assign(raw);
#endif
  if (path_str.empty()) return;

  const auto host_owner = make_host(WinHostConfig{.width = 1280.0f, .height = 4500.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  h::ModuleError err = h::ModuleError::None;
  std::string msg;
  NV_CHECK(host.load_dylib(path_str.c_str(), &err, &msg) && err == h::ModuleError::None);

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
        ++visible_measured;
        if (key == NV_TABLE_COLOR_PICKER_KEY && cp_node_id == 0u) {
          cp_node_id = reader.node_id(*owner);
        }
      }
      NV_CHECK(visible_measured >= 1u);
    }
  }
  NV_CHECK(cp_node_id != 0u);

  const auto find_status = [&]() -> std::string {
    struct Scan {
      std::string found;
      bool enter(const WinNodeVisual& n, const PaintFrame&) {
        if (found.empty() && n.text.find("presses=") != std::string::npos &&
            n.text.find("color=") != std::string::npos) {
          found = n.text;
        }
        return found.empty();
      }
      void leave(const WinNodeVisual&, const PaintFrame&, bool) {}
    } scan;
    host.visual_tree().walk(scan);
    return scan.found;
  };
  const std::string status_before = find_status();
  NV_CHECK(!status_before.empty());
  const auto cp_frame = host.visual_tree().frame_of(cp_node_id);
  NV_CHECK(cp_frame.has_value() && !cp_frame->rect.empty());
  const float cx = cp_frame->rect.x + cp_frame->rect.width * 0.5f;
  const float cy = cp_frame->rect.y + cp_frame->rect.height * 0.5f;
  NV_CHECK(!host.visual_tree().owns_native_pointer_at(cx, cy));
  int dummy_hwnd = 0;
  host.visual_tree().set_native_view_handle(cp_node_id, WinNativeViewHandle{&dummy_hwnd});
  NV_CHECK(host.visual_tree().owns_native_pointer_at(cx, cy));
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, cx, cy, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_UP, cx, cy, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u);
  NV_CHECK(find_status() == status_before);
}

}  // namespace
#endif

void nv_test_win_leaf_measure_pointer_parity() {
#if NV_MOD_BUTTON && NV_MOD_TOGGLE && NV_MOD_PROGRESS && NV_MOD_CHECKBOX && NV_MOD_SLIDER && NV_MOD_SELECT && \
    NV_MOD_DATE_PICKER && NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER && NV_MOD_TIME_PICKER && NV_MOD_STEPPER
  test_win_all_eleven_controls_intrinsic_sizing();
  test_win_owns_native_pointer_and_top_layer();
  test_win_live_kitchen_sink_forms_native_controls();
#endif
}
