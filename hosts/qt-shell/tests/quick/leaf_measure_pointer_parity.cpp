// Qt 6 Quick Item 1 Slice 1A parity tests: `set_leaf_measurer` intrinsic sizing for all 11 native
// controls + `QtHost::set_surface_id` rebinding, generic `owns_native_pointer` hook + top-layer
// preservation, and live Kitchen Sink Forms cdylib verification.
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#include <nv/qt/component.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/detail/runtime_scene_guard.hpp>

#if NV_MOD_BUTTON && NV_MOD_TOGGLE && NV_MOD_PROGRESS && NV_MOD_CHECKBOX && NV_MOD_SLIDER && NV_MOD_SELECT && \
    NV_MOD_DATE_PICKER && NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER && NV_MOD_TIME_PICKER && NV_MOD_STEPPER
#include <nv/button/nv_button_policy.generated.h>
#include <nv/button/nv_button_tables.generated.h>
#include <nv/checkbox/nv_checkbox_policy.generated.h>
#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/color_picker/nv_color_picker_policy.generated.h>
#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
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
#endif

#include <array>
#include <cstdlib>
#include <memory>
#include <unordered_set>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

#if NV_MOD_BUTTON && NV_MOD_TOGGLE && NV_MOD_PROGRESS && NV_MOD_CHECKBOX && NV_MOD_SLIDER && NV_MOD_SELECT && \
    NV_MOD_DATE_PICKER && NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER && NV_MOD_TIME_PICKER && NV_MOD_STEPPER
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

void test_quick_all_eleven_controls_intrinsic_sizing_and_surface_rebind() {
  constexpr uint32_t kBtn = 2u, kToggle = 3u, kProg = 4u, kCb = 5u, kSlH = 6u, kSlV = 7u, kSel = 8u, kDp = 9u,
                     kSeg = 10u, kCp = 11u, kTp = 12u, kStp = 13u, kChild = 14u;
  constexpr uint32_t kSelRes = 90u, kSegRes = 91u;

  const std::array<nv::select::SelectOptionView, 2> sel_opts{{{"a", "Alpha", false}, {"b", "Beta", false}}};
  const std::array<nv::segmented_control::SegmentOptionView, 3> seg_opts{{
      {"d", "Day", false},
      {"w", "Week", false},
      {"m", "Month", false},
  }};

  const auto build_scene = [&](h::Nv02Writer& w) {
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
  };

  const auto check_all = [&](QtHost& host) {
    NV_CHECK(scene_rect(host, kBtn).width > 32.0f &&
             approx(scene_rect(host, kBtn).height, NV_BUTTON_HEIGHT_PX[NV_BUTTON_SIZE_MD]));
    NV_CHECK(approx(scene_rect(host, kToggle).width, NV_TOGGLE_CAPSULE_WIDTH_PX) &&
             approx(scene_rect(host, kToggle).height, NV_TOGGLE_CAPSULE_HEIGHT_PX));
    NV_CHECK(approx(scene_rect(host, kProg).width, NV_PROGRESS_DEFAULT_WIDTH_PX) &&
             approx(scene_rect(host, kProg).height, NV_PROGRESS_DEFAULT_HEIGHT_PX));
    NV_CHECK(approx(scene_rect(host, kCb).width, NV_CHECKBOX_BOX_SIZE_PX) &&
             approx(scene_rect(host, kCb).height, NV_CHECKBOX_BOX_SIZE_PX));
    NV_CHECK(approx(scene_rect(host, kSlH).width, NV_SLIDER_DEFAULT_LENGTH_PX) &&
             approx(scene_rect(host, kSlH).height, NV_SLIDER_THICKNESS_PX));
    NV_CHECK(approx(scene_rect(host, kSlV).width, NV_SLIDER_THICKNESS_PX) &&
             approx(scene_rect(host, kSlV).height, NV_SLIDER_DEFAULT_LENGTH_PX));
    // Content-sized trigger: "Alpha" + padding, chevron and gap, not a fixed box.
    NV_CHECK(scene_rect(host, kSel).width >= NV_SELECT_MIN_WIDTH_PX - 0.5f && scene_rect(host, kSel).width < 140.0f &&
             approx(scene_rect(host, kSel).height, NV_SELECT_DEFAULT_HEIGHT_PX));
    NV_CHECK(approx(scene_rect(host, kDp).width, NV_DATE_PICKER_DEFAULT_WIDTH_PX) &&
             approx(scene_rect(host, kDp).height, NV_DATE_PICKER_DEFAULT_HEIGHT_PX));
    const float seg_min3 =
        static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX * 3u + NV_SEGMENTED_CONTROL_INNER_INSET_PX * 2u);
    NV_CHECK(scene_rect(host, kSeg).width >= seg_min3 - 0.5f &&
             approx(scene_rect(host, kSeg).height, NV_SEGMENTED_CONTROL_DEFAULT_HEIGHT_PX));
    NV_CHECK(approx(scene_rect(host, kCp).width, NV_COLOR_PICKER_DEFAULT_WIDTH_PX) &&
             approx(scene_rect(host, kCp).height, NV_COLOR_PICKER_DEFAULT_HEIGHT_PX));
    NV_CHECK(approx(scene_rect(host, kTp).width, NV_TIME_PICKER_DEFAULT_WIDTH_PX) &&
             approx(scene_rect(host, kTp).height, NV_TIME_PICKER_DEFAULT_HEIGHT_PX));
    NV_CHECK(approx(scene_rect(host, kStp).width, NV_STEPPER_DEFAULT_WIDTH_PX) &&
             approx(scene_rect(host, kStp).height, NV_STEPPER_DEFAULT_HEIGHT_PX));
  };

  ScriptedApp app;
  build_scene(app.w);

  QuickHarness q(QSize(600, 900));
  QtHost& host = q.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  check_all(host);
  (void)q.grab();

  // Wide-label SegmentedControl option update triggers automatic relayout; empty options shrink to 1-segment floor.
  const float seg_min3 =
      static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX * 3u + NV_SEGMENTED_CONTROL_INNER_INSET_PX * 2u);
  const std::array<nv::segmented_control::SegmentOptionView, 3> wide_opts{{
      {"a", "Quarterly Forecast", false},
      {"b", "Annual Overview", false},
      {"c", "Custom Range", false},
  }};
  app.w.define_resource(kSegRes, nv::segmented_control::kSegmentedOptionsKind,
                        nv::segmented_control::encode_segmented_options_bytes(wide_opts));
  (void)app.w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, "Quarterly Forecast\nAnnual Overview\nCustom Range");
  flush(host);
  NV_CHECK(scene_rect(host, kSeg).width > seg_min3 + 40.0f);

  const std::array<nv::segmented_control::SegmentOptionView, 0> empty_opts{};
  app.w.define_resource(kSegRes, nv::segmented_control::kSegmentedOptionsKind,
                        nv::segmented_control::encode_segmented_options_bytes(empty_opts));
  (void)app.w.set_str(kSeg, NV_TABLE_SEGMENTED_CONTROL_DESC, NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, "");
  flush(host);
  const float seg_min1 =
      static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX + NV_SEGMENTED_CONTROL_INNER_INSET_PX * 2u);
  NV_CHECK(approx(scene_rect(host, kSeg).width, seg_min1));

  // Visual-child deferral: adding a visible 12x12 child defers `measure_leaf` to children.
  app.w.create(kChild);
  size_node(app.w, kChild, 12.0f, 12.0f);
  const uint32_t cp_kids[] = {kChild};
  app.w.set_children(kCp, cp_kids);
  flush(host);
  NV_CHECK(approx(scene_rect(host, kCp).width, 12.0f) && approx(scene_rect(host, kCp).height, 12.0f));

  // Surface recreation (`set_surface_id`) clears old session & rebinds all 11 leaf measurers.
  ScriptedApp app2;
  build_scene(app2.w);
  host.set_surface_id(7u);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  check_all(host);
  (void)q.grab();
}

void test_quick_owns_native_pointer_hook_and_top_layer() {
  // Custom Quick native plugin claiming primary pointer ownership for enabled `nv.color_picker` nodes.
  class OwningQuickPlugin final : public QtQuickNativeViewComponent {
   public:
    uint64_t table_key() const noexcept override { return NV_TABLE_COLOR_PICKER_KEY; }
    bool has_leaf_measurer() const noexcept override { return true; }
    bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
      return nv::host::leaf_measure_fixed_box(input, 44.0f, 32.0f, out_w, out_h);
    }
    bool owns_native_pointer(uint32_t node_id, QQuickItem* const& item) const noexcept override {
      return item != nullptr && owned_.contains(node_id);
    }
    void mount_batch(QtQuickSyncContext& ctx, const h::SceneReader&, const h::SceneTables&,
                     std::span<h::MountItem<QQuickItem*>> items, h::ResourceLookup) override {
      for (auto& it : items) {
        auto* qitem = new QQuickItem(ctx.root_item);
        qitem->setVisible(true);
        *it.handle = qitem;
        owned_.insert(it.id);
      }
    }
    void sync_batch(QtQuickSyncContext&, const h::SceneReader& reader, const h::SceneTables& tables,
                    const h::TableReader& tbl, std::span<const h::SyncItem<QQuickItem*>> items,
                    std::span<const uint32_t> detached_owners) override {
      for (const uint32_t id : detached_owners) owned_.erase(id);
      nv::color_picker::ColorPickerResolvedState st;
      for (const auto& it : items) {
        if (nv::color_picker::resolve_color_picker_state(reader, tables, tbl, it.index, st) &&
            !st.effective_disabled()) {
          owned_.insert(it.id);
        } else {
          owned_.erase(it.id);
        }
      }
    }
    void unmount_batch(QtQuickSyncContext&, std::span<h::UnmountItem<QQuickItem*>> items) override {
      for (auto& it : items) owned_.erase(it.id);
    }
    void clear() noexcept override { owned_.clear(); }

   private:
    std::unordered_set<uint32_t> owned_;
  };

  constexpr uint32_t kBox = 2u, kCp = 3u, kCp2 = 5u, kPop = 4u, kPopCp = 6u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START);
  for (uint32_t id : {kBox, kCp, kCp2, kPop, kPopCp}) w.create(id);
  size_node(w, kBox, 80.0f, 30.0f);
  const auto ptr_evs = {NV_INTERACTION_EVENT_POINTER_DOWN, NV_INTERACTION_EVENT_POINTER_MOVE,
                        NV_INTERACTION_EVENT_POINTER_UP, NV_INTERACTION_EVENT_PRESS};
  subscribe(w, kBox, ptr_evs);
  w.set(kCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(37, 99, 235));
  (void)w.set_str(kCp, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "quick_anchor");
  subscribe(w, kCp, ptr_evs);
  w.set(kCp2, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(239, 68, 68));
  subscribe(w, kCp2, ptr_evs);

  w.set(kPop, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(200.0f));
  w.set(kPop, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(10.0f));
  size_node(w, kPop, 80.0f, 40.0f);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_POPOVER);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, 0u);
  w.set(kPopCp, NV_TABLE_COLOR_PICKER_DESC, NV_TABLE_COLOR_PICKER_VALUE, h::rgba(16, 185, 129));
  subscribe(w, kPopCp, ptr_evs);
  const uint32_t pop_kids[] = {kPopCp};
  w.set_children(kPop, pop_kids);
  const uint32_t kids[] = {kBox, kCp, kCp2, kPop};
  w.set_children(1u, kids);

  QuickHarness q(QSize(320, 200));
  NV_CHECK(q.host().register_quick_native_component(std::make_unique<OwningQuickPlugin>()));
  NV_CHECK(q.host().attach_interface(&ScriptedApp::get_interface));
  (void)q.grab();

  size_t mark = app.events.size();
  q.press(q.center(kBox));
  NV_CHECK(count_pointer_down(app.events, mark, kBox) == 1u);

  // Enabled owning Quick plugin suppresses full DOWN -> MOVE -> UP -> PRESS stream.
  mark = app.events.size();
  q.mouse(QEvent::MouseButtonPress, q.center(kCp), Qt::LeftButton, Qt::LeftButton);
  q.mouse(QEvent::MouseMove, q.center(kCp) + QPointF(4.0, 0.0), Qt::NoButton, Qt::LeftButton);
  q.mouse(QEvent::MouseButtonRelease, q.center(kCp) + QPointF(4.0, 0.0), Qt::LeftButton, Qt::NoButton);
  NV_CHECK(count_pointer_event(app.events, mark, kCp, NV_INTERACTION_EVENT_POINTER_DOWN) == 0u);
  NV_CHECK(count_pointer_event(app.events, mark, kCp, NV_INTERACTION_EVENT_POINTER_MOVE) == 0u);
  NV_CHECK(count_pointer_event(app.events, mark, kCp, NV_INTERACTION_EVENT_POINTER_UP) == 0u);
  NV_CHECK(count_pointer_event(app.events, mark, kCp, NV_INTERACTION_EVENT_PRESS) == 0u);

  // Secondary button passes through.
  mark = app.events.size();
  q.mouse(QEvent::MouseButtonPress, q.center(kCp), Qt::RightButton, Qt::RightButton);
  NV_CHECK(count_pointer_down(app.events, mark, kCp) == 1u);
  q.mouse(QEvent::MouseButtonRelease, q.center(kCp), Qt::RightButton, Qt::NoButton);

  // Open light-dismiss popover anchored to kCp: pressing inside kPopCp OR on anchor kCp does NOT dismiss.
  (void)w.set_str(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_ANCHOR_ID, "quick_anchor");
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(q.host());
  app.events.clear();
  const NvLayoutRect pop_r = overlay_rect(q.host(), kPop);
  q.press(QPointF(pop_r.x + 10.0f, pop_r.y + 10.0f));
  NV_CHECK(app.close_count(kPop) == 0u);
  NV_CHECK(count_pointer_down(app.events, 0u, kPopCp) == 0u);
  q.press(q.center(kCp));
  NV_CHECK(app.close_count(kPop) == 0u);

  // Outside owning Quick plugin (kCp2) still light-dismisses while suppressing PointerDown.
  q.press(q.center(kCp2));
  NV_CHECK(app.close_count(kPop) == 1u);
  NV_CHECK(count_pointer_down(app.events, 0u, kCp2) == 0u);

  // Open modal barrier blocks press cleanly.
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_MODAL);
  w.set(kPop, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS,
        NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_BACKDROP_SCRIM | NV_OVERLAY_FLAGS_LIGHT_DISMISS);
  flush(q.host());
  app.events.clear();
  q.press(q.center(kCp2));
  NV_CHECK(app.close_count(kPop) == 1u);
  NV_CHECK(count_pointer_down(app.events, 0u, kCp2) == 0u);
}

void test_quick_live_kitchen_sink_forms_native_controls() {
  const char* path = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
  if (path == nullptr || *path == '\0') return;

  QuickHarness q(QSize(1280, 2000));
  nv::host_modules::register_component_plugins(q.host());
  NV_CHECK(q.item->loadDylib(QString::fromUtf8(path)));

  NvMapEntry prop{};
  prop.key = NvStrSlice{reinterpret_cast<const uint8_t*>("section"), 7u};
  prop.value.tag = NV_VAL_STR;
  prop.value.data.str_val = NvStrSlice{reinterpret_cast<const uint8_t*>("forms"), 5u};
  NV_CHECK(q.host().session().runtime().set_props(&prop, 1u) == NV_RUNTIME_OK);
  (void)q.host().pump();
  (void)q.grab();

  const std::array<uint64_t, 9> control_keys = {
      NV_TABLE_BUTTON_KEY, NV_TABLE_TOGGLE_KEY,         NV_TABLE_PROGRESS_KEY,
      NV_TABLE_CHECKBOX_KEY, NV_TABLE_SLIDER_KEY,       NV_TABLE_SELECT_KEY,
      NV_TABLE_DATE_PICKER_KEY, NV_TABLE_SEGMENTED_CONTROL_KEY, NV_TABLE_COLOR_PICKER_KEY,
  };
  auto guard = q.host().session().runtime().acquire_scene();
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
    }
    NV_CHECK(visible_measured >= 1u);
  }
}
#endif

}  // namespace

void nv_test_qt_quick_leaf_measure_pointer_parity() {
#if NV_MOD_BUTTON && NV_MOD_TOGGLE && NV_MOD_PROGRESS && NV_MOD_CHECKBOX && NV_MOD_SLIDER && NV_MOD_SELECT && \
    NV_MOD_DATE_PICKER && NV_MOD_SEGMENTED_CONTROL && NV_MOD_COLOR_PICKER && NV_MOD_TIME_PICKER && NV_MOD_STEPPER
  test_quick_all_eleven_controls_intrinsic_sizing_and_surface_rebind();
  test_quick_owns_native_pointer_hook_and_top_layer();
  test_quick_live_kitchen_sink_forms_native_controls();
#endif
}
