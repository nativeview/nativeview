// Standalone Apple (`nv::segmented_control_apple`) plugin verification:
// - Real `NSSegmentedControl` mounted for standalone `nv.segmented_control` syncing `options`
//   (`nv.res.segmented_options` zero-copy), `selected_index` (valid, `-1`, out-of-bounds),
//   per-segment disabled state, `selectedSegmentBezelColor` (`tint`), `enabled` (table +
//   `Interaction.disabled` + ancestor subtree), RTL `userInterfaceLayoutDirection`,
//   `refusesFirstResponder`, non-doubled `Visual::opacity`, and accessibility.
// - `measure_leaf` sizes to the real `NSSegmentedControl` holding every `sizing_labels` line,
//   shrinks under MinContent, falls back off the main thread at the last native height, and
//   defers to visual children.
// - Disabled segment selection and disabled/ancestor-disabled controls dispatch zero events.
// - Rejected controlled selection emits `NV_SEGMENTED_CONTROL_EVENT_CHANGE` (`payload[0] = idx`)
//   and snaps `NSSegmentedControl.selectedSegment` back to `controlledIndex`.
// - In-place resource update, synchronous self-destruct on dispatch, visual children swaps,
//   and clean teardown with zero UAF.

#import <nv/macos_shell/testing/harness.hpp>
#import <nv/segmented_control/apple/plugin.h>

#include <nv/segmented_control/nv_segmented_control_policy.generated.h>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/options.hpp>
#include <nv/testing/synthetic_scene.hpp>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <initializer_list>
#include <limits>
#include <span>
#include <string>
#include <thread>
#include <vector>

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

constexpr uint8_t kSegmentedSlot = 28u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

using nv::segmented_control::SegmentOptionView;

std::vector<uint8_t> encode_segmented_options(std::initializer_list<SegmentOptionView> opts) {
  return nv::segmented_control::encode_segmented_options_bytes(
      std::span<const SegmentOptionView>(opts.begin(), opts.size()));
}

void declare_tables_with_segmented(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_SEGMENTED_CONTROL_KEY},
      Key64{NV_TABLE_SEGMENTED_CONTROL_SCHEMA_HASH},
      kSegmentedSlot,
      NV_TABLE_SEGMENTED_CONTROL_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_SEGMENTED_CONTROL_FLAGS),
      NV_TABLE_SEGMENTED_CONTROL_DEFAULTS,
      NV_TABLE_SEGMENTED_CONTROL_WORD_EFFECTS,
      NV_TABLE_SEGMENTED_CONTROL_STR_WORDS,
      NV_TABLE_SEGMENTED_CONTROL_RESOURCE_WORDS,
      NV_TABLE_SEGMENTED_CONTROL_NAME,
      static_cast<uint8_t>(NV_TABLE_SEGMENTED_CONTROL_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_segmented_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::segmented_control::apple::make_segmented_control_view_component()];
  return v;
}

/// Border-box size AppKit gives a `NSSegmentedControl` holding `labels`, rounded up.
NSSize native_segments_size(NSArray<NSString *> *labels) {
  NSSegmentedControl *probe = [NSSegmentedControl segmentedControlWithLabels:labels
                                                                trackingMode:NSSegmentSwitchTrackingSelectOne
                                                                      target:nil
                                                                      action:nil];
  probe.segmentDistribution = NSSegmentDistributionFillEqually;
  const NSSize fit = probe.fittingSize;
  return NSMakeSize(std::ceil(fit.width), std::ceil(fit.height));
}

void test_measure_leaf() {
  auto plugin = nv::segmented_control::apple::make_segmented_control_view_component();
  EXPECT(plugin->has_leaf_measurer());

  static const char kLabels[] = "Day\nExtended Label\nYear";
  std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
  std::memcpy(row.data(), NV_TABLE_SEGMENTED_CONTROL_DEFAULTS, sizeof(row));
  NvLeafMeasureInput input{};
  input.known_width = std::numeric_limits<float>::quiet_NaN();
  input.known_height = std::numeric_limits<float>::quiet_NaN();
  input.avail_width = std::numeric_limits<float>::quiet_NaN();
  input.avail_height = std::numeric_limits<float>::quiet_NaN();
  input.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  input.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  input.row_words = row.data();
  input.row_word_count = NV_TABLE_SEGMENTED_CONTROL_WORDS;
  input.text_slab = NvStrSlice{reinterpret_cast<const uint8_t *>(kLabels), sizeof(kLabels) - 1u};

  // No labels: the real control with one empty segment.
  const NSSize empty = native_segments_size(@[ @"" ]);
  float w = 0.0f, h = 0.0f;
  EXPECT(plugin->measure_leaf(input, w, h));
  EXPECT(w == static_cast<float>(empty.width) && h == static_cast<float>(empty.height));

  // Every `sizing_labels` line: the real control holding them, at AppKit's control height rather
  // than the policy height.
  nv::testing::write_field_str(row.data(), NV_TABLE_SEGMENTED_CONTROL_SIZING_LABELS, 0u, sizeof(kLabels) - 1u);
  const NSSize native = native_segments_size(@[ @"Day", @"Extended Label", @"Year" ]);
  EXPECT(plugin->measure_leaf(input, w, h));
  EXPECT(w == static_cast<float>(native.width) && h == static_cast<float>(native.height));
  EXPECT(h > 0.0f && h != static_cast<float>(NV_SEGMENTED_CONTROL_DEFAULT_HEIGHT_PX));

  // MinContent shrinks to the minimum segments, never past the native width.
  input.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  float min_w = 0.0f, min_h = 0.0f;
  EXPECT(plugin->measure_leaf(input, min_w, min_h));
  const float min_segments = 3.0f * static_cast<float>(NV_SEGMENTED_CONTROL_MIN_SEGMENT_WIDTH_PX) +
                             2.0f * static_cast<float>(NV_SEGMENTED_CONTROL_INNER_INSET_PX);
  EXPECT(min_w == std::min(w, min_segments) && min_h == h);
  input.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;

  // Off the main thread AppKit cannot be asked: the shared content measure (no text measurer: the
  // minimum segments) at the last native height.
  float bg_w = 0.0f, bg_h = 0.0f;
  bool bg_ok = false;
  std::thread([&] { bg_ok = plugin->measure_leaf(input, bg_w, bg_h); }).join();
  EXPECT(bg_ok && bg_w == min_segments && bg_h == h);

  // Visual children must immediately defer (`false`).
  input.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  EXPECT(!plugin->measure_leaf(input, w, h));
}

void test_native_segmented_props_disabled_opacity_focusable_rtl_and_a11y() {
  Nv02FrameBuilder b(1u);
  declare_tables_with_segmented(b);
  const std::vector<uint8_t> opt_bytes = encode_segmented_options({
      {"day", "Day", false},
      {"week", "Week", true},
      {"month", "Month", false},
  });
  b.define_resource(11u, Key64{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND}, opt_bytes);
  // Malformed resources: unknown flag, bad padding, invalid UTF-8, truncated, count > 32 -> 0 segments safely.
  const std::vector<uint8_t> bad_flags = {1, 0, 0, 0, 0b10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0};
  std::vector<uint8_t> bad_pad = opt_bytes;
  bad_pad[15] = 0xFFu;  // trailing padding byte of 3-byte "day"
  std::vector<uint8_t> bad_utf8 = opt_bytes;
  bad_utf8[12] = 0xFFu;  // invalid UTF-8 start byte in "day"
  const std::vector<uint8_t> truncated(opt_bytes.begin(), opt_bytes.end() - 4);
  const std::vector<uint8_t> over_max = {33, 0, 0, 0};
  b.define_resource(12u, Key64{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND}, bad_flags);
  b.define_resource(13u, Key64{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND}, bad_pad);
  b.define_resource(14u, Key64{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND}, bad_utf8);
  b.define_resource(15u, Key64{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND}, truncated);
  b.define_resource(16u, Key64{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND}, over_max);

  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u, 9u, 10u, 11u});

  // Node 2: selected_index=2 ("Month"), tint, opacity=0.75, focusable=false, label="Range".
  {
    std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS),
              std::end(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 11u) |
                       set_field(row, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, 2u) |
                       set_field(row, NV_TABLE_SEGMENTED_CONTROL_TINT, 0xFFEB6325u);
    b.patch(kSegmentedSlot, 2u, m, row);
    b.set_string(kSegmentedSlot, 2u, NV_TABLE_SEGMENTED_CONTROL_LABEL.word, "Range");

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
            set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.75f)), vis);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u), inter);
  }

  // Node 3: selected_index=-1 (none selected), table disabled=true.
  {
    std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS),
              std::end(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 11u) |
                       set_field(row, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX, static_cast<uint32_t>(-1)) |
                       set_field(row, NV_TABLE_SEGMENTED_CONTROL_DISABLED, 1u);
    b.patch(kSegmentedSlot, 3u, m, row);
  }

  // Node 4 (disabled ancestor) -> Node 5 (child segmented control).
  {
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 4u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS),
              std::end(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS), row.begin());
    b.patch(kSegmentedSlot, 5u, set_field(row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 11u), row);
    b.set_children(4u, {5u});
  }

  // Nodes 6, 8, 9, 10, 11: malformed options resources -> 0 segments safely.
  for (auto [nid, rid] : std::array<std::pair<uint32_t, uint32_t>, 5>{{
           {6u, 12u}, {8u, 13u}, {9u, 14u}, {10u, 15u}, {11u, 16u}}}) {
    std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS),
              std::end(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS), row.begin());
    b.patch(kSegmentedSlot, nid, set_field(row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, rid), row);
  }

  // Node 7: core Interaction.disabled=true + RTL layout direction.
  {
    std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS),
              std::end(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS), row.begin());
    b.patch(kSegmentedSlot, 7u, set_field(row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 11u), row);
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 7u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 7u,
            set_field(lay, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL), lay);
  }

  b.set_children(1u, {2u, 3u, 4u, 6u, 7u, 8u, 9u, 10u, 11u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_segmented_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSSegmentedControl *s2 = (NSSegmentedControl *)[v nativeViewForNodeId:2u];
  EXPECT([s2 isKindOfClass:[NSSegmentedControl class]]);
  EXPECT(s2.trackingMode == NSSegmentSwitchTrackingSelectOne);
  EXPECT(s2.segmentCount == 3);
  EXPECT(s2.selectedSegment == 2);
  EXPECT([[s2 labelForSegment:0] isEqualToString:@"Day"]);
  EXPECT([[s2 labelForSegment:1] isEqualToString:@"Week"]);
  EXPECT([[s2 labelForSegment:2] isEqualToString:@"Month"]);
  EXPECT([s2 isEnabledForSegment:0] == YES);
  EXPECT([s2 isEnabledForSegment:1] == NO);
  EXPECT([s2 isEnabledForSegment:2] == YES);
  EXPECT(s2.enabled == YES);
  EXPECT(s2.selectedSegmentBezelColor != nil);
  EXPECT(s2.refusesFirstResponder == YES);
  EXPECT(std::abs(s2.layer.opacity - 0.75f) < 0.02f);
  EXPECT(std::abs(s2.alphaValue - 1.0) < 0.01);
  EXPECT([s2.accessibilityRole isEqualToString:NSAccessibilityRadioGroupRole]);
  EXPECT([s2.accessibilityLabel isEqualToString:@"Range"]);
  EXPECT([s2.accessibilityValue isEqual:@"Month"]);
  EXPECT(s2.accessibilityEnabled == YES);
  EXPECT(s2.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionLeftToRight);

  NSSegmentedControl *s3 = (NSSegmentedControl *)[v nativeViewForNodeId:3u];
  EXPECT([s3 isKindOfClass:[NSSegmentedControl class]]);
  EXPECT(s3.selectedSegment == -1);
  EXPECT(s3.enabled == NO);
  EXPECT(s3.accessibilityEnabled == NO);

  NSSegmentedControl *s5 = (NSSegmentedControl *)[v nativeViewForNodeId:5u];
  EXPECT([s5 isKindOfClass:[NSSegmentedControl class]] && s5.enabled == NO && s5.accessibilityEnabled == NO);

  for (uint32_t nid : {6u, 8u, 9u, 10u, 11u}) {
    NSSegmentedControl *bad = (NSSegmentedControl *)[v nativeViewForNodeId:nid];
    EXPECT([bad isKindOfClass:[NSSegmentedControl class]] && bad.segmentCount == 0);
  }

  NSSegmentedControl *s7 = (NSSegmentedControl *)[v nativeViewForNodeId:7u];
  EXPECT([s7 isKindOfClass:[NSSegmentedControl class]] && s7.enabled == NO);
  EXPECT(s7.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft);
}

struct RecordedSegmentEvent {
  uint32_t node_id;
  uint32_t event_id;
  uint32_t index;
};

struct LiveSegmentedApp {
  static constexpr uint32_t kSeg = 2u;
  static constexpr uint32_t kComposite = 3u;
  static constexpr uint32_t kCompositeChild = 4u;
  static constexpr uint32_t kHiddenChildSeg = 5u;
  static constexpr uint32_t kHiddenChild = 6u;
  static constexpr uint32_t kAncestor = 7u;
  static constexpr uint32_t kAncestorChild = 8u;
  static constexpr uint32_t kSelfDestruct = 9u;

  enum class Step : uint8_t {
    Initial = 0,
    SyncSelection,
    UpdateOptionsResource,
    DisableControl,
    EnableAndClearLabel,
    ToggleAncestorDisabledOn,
    ToggleAncestorDisabledOff,
    RemoveSelfDestruct,
    RemoveCompositeChild,
    ShowHiddenChild,
    RehideHiddenChild,
  };

  static inline LiveSegmentedApp *current = nullptr;
  static inline std::vector<RecordedSegmentEvent> events;

  bool dirty = true;
  bool auto_sync = true;
  int32_t selected_index = -1;
  Step step = Step::Initial;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveSegmentedApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveSegmentedApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveSegmentedApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    Nv02FrameBuilder b(frame_id);

    if (app->step == Step::Initial) {
      declare_tables_with_segmented(b);
      b.define_resource(21u, Key64{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND},
                        encode_segmented_options({
                            {"a", "Alpha", false},
                            {"b", "Beta", true},
                            {"c", "Gamma", false},
                        }));
      b.create_nodes({1u, kSeg, kComposite, kCompositeChild, kHiddenChildSeg, kHiddenChild,
                      kAncestor, kAncestorChild, kSelfDestruct});

      std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS),
                std::end(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS), row.begin());
      row[NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD] = NV_SEGMENTED_CONTROL_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 21u) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX,
                                   static_cast<uint32_t>(app->selected_index));
      b.patch(kSegmentedSlot, kSeg, m, row);
      b.set_string(kSegmentedSlot, kSeg, NV_TABLE_SEGMENTED_CONTROL_LABEL.word, "Mode");

      b.patch(kSegmentedSlot, kComposite, m, row);
      b.set_children(kComposite, {kCompositeChild});

      b.patch(kSegmentedSlot, kHiddenChildSeg, m, row);
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> hidden_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), hidden_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(hidden_lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), hidden_lay);
      b.set_children(kHiddenChildSeg, {kHiddenChild});

      b.patch(kSegmentedSlot, kAncestorChild, m, row);
      b.set_children(kAncestor, {kAncestorChild});

      b.patch(kSegmentedSlot, kSelfDestruct, m, row);

      b.set_children(1u, {kSeg, kComposite, kHiddenChildSeg, kAncestor, kSelfDestruct});
    } else if (app->step == Step::SyncSelection) {
      std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS),
                std::end(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS), row.begin());
      row[NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD] = NV_SEGMENTED_CONTROL_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 21u) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX,
                                   static_cast<uint32_t>(app->selected_index));
      b.patch(kSegmentedSlot, kSeg, m, row);
      b.set_string(kSegmentedSlot, kSeg, NV_TABLE_SEGMENTED_CONTROL_LABEL.word, "Mode");
    } else if (app->step == Step::UpdateOptionsResource) {
      b.define_resource(21u, Key64{NV_TABLE_SEGMENTED_CONTROL_OPTIONS_RESOURCE_KIND},
                        encode_segmented_options({
                            {"x", "X-Ray", false},
                            {"y", "Yankee", false},
                        }));
    } else if (app->step == Step::DisableControl) {
      std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS),
                std::end(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS), row.begin());
      row[NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD] = NV_SEGMENTED_CONTROL_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 21u) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX,
                                   static_cast<uint32_t>(app->selected_index)) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_DISABLED, 1u);
      b.patch(kSegmentedSlot, kSeg, m, row);
      b.set_string(kSegmentedSlot, kSeg, NV_TABLE_SEGMENTED_CONTROL_LABEL.word, "Mode");
    } else if (app->step == Step::EnableAndClearLabel) {
      std::array<uint32_t, NV_TABLE_SEGMENTED_CONTROL_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS),
                std::end(NV_TABLE_SEGMENTED_CONTROL_DEFAULTS), row.begin());
      row[NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD] = NV_SEGMENTED_CONTROL_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_SEGMENTED_CONTROL_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_OPTIONS, 21u) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_SELECTED_INDEX,
                                   static_cast<uint32_t>(app->selected_index)) |
                         set_field(row, NV_TABLE_SEGMENTED_CONTROL_DISABLED, 0u);
      b.patch(kSegmentedSlot, kSeg, m, row);
      b.set_string(kSegmentedSlot, kSeg, NV_TABLE_SEGMENTED_CONTROL_LABEL.word, "");
    } else if (app->step == Step::ToggleAncestorDisabledOn) {
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kAncestor,
              set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    } else if (app->step == Step::ToggleAncestorDisabledOff) {
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kAncestor,
              set_field(inter, NV_TABLE_INTERACTION_DISABLED, 0u), inter);
    } else if (app->step == Step::RemoveSelfDestruct) {
      b.set_children(1u, {kSeg, kComposite, kHiddenChildSeg, kAncestor}).remove_nodes({kSelfDestruct});
    } else if (app->step == Step::RemoveCompositeChild) {
      b.set_children(kComposite, {}).remove_nodes({kCompositeChild});
    } else if (app->step == Step::ShowHiddenChild) {
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX), lay);
    } else if (app->step == Step::RehideHiddenChild) {
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), lay);
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<LiveSegmentedApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_SEGMENTED_CONTROL_KEY) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        events.push_back(RecordedSegmentEvent{nid, ev.event, ev.payload[0]});
        if (nid == kSeg && ev.event == NV_SEGMENTED_CONTROL_EVENT_CHANGE && app->auto_sync) {
          app->selected_index = static_cast<int32_t>(ev.payload[0]);
          app->step = Step::SyncSelection;
          app->dirty = true;
        } else if (nid == kSelfDestruct && ev.event == NV_SEGMENTED_CONTROL_EVENT_CHANGE) {
          app->step = Step::RemoveSelfDestruct;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveSegmentedApp::Step next) {
  LiveSegmentedApp::current->step = next;
  LiveSegmentedApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_segmented_events_snapback_resource_update_and_child_swaps() {
  LiveSegmentedApp::events.clear();
  RCTNvMacComponentView *v = make_segmented_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveSegmentedApp::get_interface surfaceId:98u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  NSSegmentedControl *seg = (NSSegmentedControl *)[v nativeViewForNodeId:LiveSegmentedApp::kSeg];
  EXPECT([seg isKindOfClass:[NSSegmentedControl class]]);
  EXPECT(seg.segmentCount == 3);
  EXPECT(seg.selectedSegment == -1);
  EXPECT(LiveSegmentedApp::events.empty());

  // 1. Selecting disabled segment (index 1 = "Beta") dispatches ZERO events and snaps back to -1.
  seg.selectedSegment = 1;
  EXPECT([seg sendAction:seg.action to:seg.target]);
  EXPECT(LiveSegmentedApp::events.empty());
  EXPECT(seg.selectedSegment == -1);

  // 2. Rejected controlled selection (auto_sync = false) emits Change(2) and snaps back to -1.
  LiveSegmentedApp::current->auto_sync = false;
  seg.selectedSegment = 2;
  EXPECT([seg sendAction:seg.action to:seg.target]);
  EXPECT(LiveSegmentedApp::events.size() == 1u);
  if (LiveSegmentedApp::events.size() == 1u) {
    EXPECT(LiveSegmentedApp::events[0].node_id == LiveSegmentedApp::kSeg);
    EXPECT(LiveSegmentedApp::events[0].event_id == NV_SEGMENTED_CONTROL_EVENT_CHANGE);
    EXPECT(LiveSegmentedApp::events[0].index == 2u);
  }
  EXPECT(seg.selectedSegment == -1);

  // 3. Accepted selection updates NSSegmentedControl to index 2 ("Gamma").
  LiveSegmentedApp::events.clear();
  LiveSegmentedApp::current->auto_sync = true;
  seg.selectedSegment = 2;
  EXPECT([seg sendAction:seg.action to:seg.target]);
  EXPECT(LiveSegmentedApp::events.size() == 1u && LiveSegmentedApp::events[0].index == 2u);
  EXPECT(seg.selectedSegment == 2);

  // 3b. Clicking already-selected segment (index 2) is suppressed (ZERO events).
  LiveSegmentedApp::events.clear();
  seg.selectedSegment = 2;
  EXPECT([seg sendAction:seg.action to:seg.target]);
  EXPECT(LiveSegmentedApp::events.empty());
  EXPECT(seg.selectedSegment == 2);

  // 4. Rejected selection from index 2 -> 0 snaps back to index 2 with zero recursion.
  LiveSegmentedApp::events.clear();
  LiveSegmentedApp::current->auto_sync = false;
  seg.selectedSegment = 0;
  EXPECT([seg sendAction:seg.action to:seg.target]);
  EXPECT(LiveSegmentedApp::events.size() == 1u && LiveSegmentedApp::events[0].index == 0u);
  EXPECT(seg.selectedSegment == 2);

  // 5. In-place resource mutation updates segments 3 -> 2 and clamps out-of-bounds index 2 -> -1.
  LiveSegmentedApp::events.clear();
  step_live_app(v, LiveSegmentedApp::Step::UpdateOptionsResource);
  EXPECT(seg.segmentCount == 2);
  EXPECT([[seg labelForSegment:0] isEqualToString:@"X-Ray"]);
  EXPECT([[seg labelForSegment:1] isEqualToString:@"Yankee"]);
  EXPECT(seg.selectedSegment == -1);
  EXPECT(LiveSegmentedApp::events.empty());

  // 6. Disabled guard blocks action dispatch; clearing label clears stale accessibilityLabel.
  EXPECT(nv::apple::owns_native_pointer(seg));
  EXPECT(!nv::apple::owns_continuous_drag(seg));
  LiveSegmentedApp::current->selected_index = 0;
  step_live_app(v, LiveSegmentedApp::Step::DisableControl);
  EXPECT(!seg.enabled);
  EXPECT(!nv::apple::owns_native_pointer(seg));
  seg.selectedSegment = 1;
  (void)[seg sendAction:seg.action to:seg.target];
  EXPECT(LiveSegmentedApp::events.empty());
  EXPECT(seg.selectedSegment == 0);
  EXPECT([seg.accessibilityLabel isEqualToString:@"Mode"]);

  step_live_app(v, LiveSegmentedApp::Step::EnableAndClearLabel);
  EXPECT(seg.enabled);
  EXPECT(nv::apple::owns_native_pointer(seg));
  EXPECT(seg.accessibilityLabel == nil);

  // 6b. Dynamic ancestor Interaction::disabled toggle re-syncs child NSSegmentedControl.
  NSSegmentedControl *ancChild = (NSSegmentedControl *)[v nativeViewForNodeId:LiveSegmentedApp::kAncestorChild];
  EXPECT([ancChild isKindOfClass:[NSSegmentedControl class]] && ancChild.enabled == YES);
  step_live_app(v, LiveSegmentedApp::Step::ToggleAncestorDisabledOn);
  EXPECT(ancChild.enabled == NO && ancChild.accessibilityEnabled == NO);
  step_live_app(v, LiveSegmentedApp::Step::ToggleAncestorDisabledOff);
  EXPECT(ancChild.enabled == YES && ancChild.accessibilityEnabled == YES);

  // 6c. Synchronous node removal inside Change dispatch leaves target invalidated without UAF.
  NSSegmentedControl *selfDestruct = (NSSegmentedControl *)[v nativeViewForNodeId:LiveSegmentedApp::kSelfDestruct];
  EXPECT([selfDestruct isKindOfClass:[NSSegmentedControl class]]);
  selfDestruct.selectedSegment = 0;
  EXPECT([selfDestruct sendAction:selfDestruct.action to:selfDestruct.target]);
  EXPECT([v nativeViewForNodeId:LiveSegmentedApp::kSelfDestruct] == nil);
  EXPECT(selfDestruct.target == nil);

  // 7. Visual children guard + dynamic child removal and display:none swaps.
  NSView *composite = [v nativeViewForNodeId:LiveSegmentedApp::kComposite];
  EXPECT([composite isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![composite isKindOfClass:[NSSegmentedControl class]]);
  EXPECT(!nv::apple::owns_native_pointer(composite));
  EXPECT([composite.accessibilityRole isEqualToString:NSAccessibilityRadioGroupRole]);

  step_live_app(v, LiveSegmentedApp::Step::RemoveCompositeChild);
  EXPECT([[v nativeViewForNodeId:LiveSegmentedApp::kComposite] isKindOfClass:[NSSegmentedControl class]]);

  EXPECT([[v nativeViewForNodeId:LiveSegmentedApp::kHiddenChildSeg] isKindOfClass:[NSSegmentedControl class]]);
  step_live_app(v, LiveSegmentedApp::Step::ShowHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveSegmentedApp::kHiddenChildSeg] isKindOfClass:[NvAppleContainerView class]]);
  step_live_app(v, LiveSegmentedApp::Step::RehideHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveSegmentedApp::kHiddenChildSeg] isKindOfClass:[NSSegmentedControl class]]);

  // 8. Clean teardown detaches target/action with zero UAF.
  [v.nvHost clearNativeNodeViews];
  EXPECT(seg.target == nil);
  EXPECT(seg.action == nullptr);
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_measure_leaf();
    test_native_segmented_props_disabled_opacity_focusable_rtl_and_a11y();
    test_live_segmented_events_snapback_resource_update_and_child_swaps();
    std::printf("apple_segmented_control_plugin_test: %s (%d failure(s))\n",
                g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
