// Standalone Apple (`nv::select_apple`) plugin verification:
// - Real `NSPopUpButton` mounted for standalone `nv.select` syncing `options` (`nv.res.select_options`),
//   `selected_index` (valid, `-1` unselected + placeholder, out of bounds), disabled option items
//   (`autoenablesItems == NO`), `tint` (`contentTintColor`), `disabled` (table + `Interaction.disabled`
//   + ancestor subtree `Interaction.disabled`), `focusable == false` (`refusesFirstResponder`),
//   non-doubled `Visual::opacity`, and accessibility (`NSAccessibilityPopUpButtonRole`, label, value, enabled).
// - Programmatic sync and in-place resource mutation never fire recursive `Change` events.
// - User selection dispatches `NV_SELECT_EVENT_CHANGE` on `NV_TABLE_SELECT_KEY` with index in `payload[0]`.
// - Disabled option selection and disabled/ancestor-disabled controls dispatch zero events.
// - Rejected controlled selection snaps `NSPopUpButton` back to `controlledIndex` (valid or `-1` placeholder).
// - `measure_leaf` sizes to the real `NSPopUpButton` fitting every trigger label, floors at the
//   minimum width, falls back off the main thread at the last native height, and defers to
//   visual children.
// - Visual children guard + dynamic child removal and `display: none` swaps (`NvAppleContainerView`
//   <-> `NSPopUpButton`), and clean target detachment on teardown with zero UAF.

#import <nv/macos_shell/testing/harness.hpp>
#import <nv/select/apple/plugin.h>

#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>
#include <nv/testing/synthetic_scene.hpp>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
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

constexpr uint8_t kSelectSlot = 26u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

using nv::select::SelectOptionView;

std::vector<uint8_t> encode_select_options(std::initializer_list<SelectOptionView> opts) {
  return nv::select::encode_select_options_bytes(std::span<const SelectOptionView>(opts.begin(), opts.size()));
}

void declare_tables_with_select(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_SELECT_KEY},
      Key64{NV_TABLE_SELECT_SCHEMA_HASH},
      kSelectSlot,
      NV_TABLE_SELECT_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_SELECT_FLAGS),
      NV_TABLE_SELECT_DEFAULTS,
      NV_TABLE_SELECT_WORD_EFFECTS,
      NV_TABLE_SELECT_STR_WORDS,
      NV_TABLE_SELECT_RESOURCE_WORDS,
      NV_TABLE_SELECT_NAME,
      static_cast<uint8_t>(NV_TABLE_SELECT_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_select_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::select::apple::make_select_view_component()];
  return v;
}

void test_native_select_props_placeholder_disabled_opacity_focusable_and_a11y() {
  Nv02FrameBuilder b(1u);
  declare_tables_with_select(b);
  const std::vector<uint8_t> opt_bytes = encode_select_options({
      {"us", "United States", false},
      {"de", "Germany", true},
      {"jp", "Japan", false},
  });
  b.define_resource(11u, Key64{NV_TABLE_SELECT_OPTIONS_RESOURCE_KIND}, opt_bytes);
  // Malformed resource: invalid flag bit -> cleanly yields 0 options.
  const std::vector<uint8_t> bad_bytes = {1, 0, 0, 0, 0b10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0};
  b.define_resource(12u, Key64{NV_TABLE_SELECT_OPTIONS_RESOURCE_KIND}, bad_bytes);

  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u, 7u});

  // Node 2: selected_index=2 ("Japan"), tint, opacity=0.75, focusable=false, label="Country".
  {
    std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SELECT_DEFAULTS), std::end(NV_TABLE_SELECT_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SELECT_OPTIONS, 11u) |
                       set_field(row, NV_TABLE_SELECT_SELECTED_INDEX, 2u) |
                       set_field(row, NV_TABLE_SELECT_TINT, 0xFFEB6325u);
    b.patch(kSelectSlot, 2u, m, row);
    b.set_string(kSelectSlot, 2u, NV_TABLE_SELECT_PLACEHOLDER.word, "Pick one");
    b.set_string(kSelectSlot, 2u, NV_TABLE_SELECT_LABEL.word, "Country");

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
            set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.75f)), vis);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u), inter);
  }

  // Node 3: selected_index=-1 (unselected -> placeholder title), table disabled=true.
  {
    std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SELECT_DEFAULTS), std::end(NV_TABLE_SELECT_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_SELECT_OPTIONS, 11u) |
                       set_field(row, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(-1)) |
                       set_field(row, NV_TABLE_SELECT_DISABLED, 1u);
    b.patch(kSelectSlot, 3u, m, row);
    b.set_string(kSelectSlot, 3u, NV_TABLE_SELECT_PLACEHOLDER.word, "Choose...");
  }

  // Node 4 (disabled ancestor) -> Node 5 (child select).
  {
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 4u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SELECT_DEFAULTS), std::end(NV_TABLE_SELECT_DEFAULTS), row.begin());
    b.patch(kSelectSlot, 5u, set_field(row, NV_TABLE_SELECT_OPTIONS, 11u), row);
    b.set_children(4u, {5u});
  }

  // Node 6: malformed options resource -> 0 items safely.
  {
    std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SELECT_DEFAULTS), std::end(NV_TABLE_SELECT_DEFAULTS), row.begin());
    b.patch(kSelectSlot, 6u, set_field(row, NV_TABLE_SELECT_OPTIONS, 12u), row);
  }

  // Node 7: core Interaction.disabled=true + RTL layout direction.
  {
    std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
    std::copy(std::begin(NV_TABLE_SELECT_DEFAULTS), std::end(NV_TABLE_SELECT_DEFAULTS), row.begin());
    b.patch(kSelectSlot, 7u, set_field(row, NV_TABLE_SELECT_OPTIONS, 11u), row);
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 7u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 7u,
            set_field(lay, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL), lay);
  }

  b.set_children(1u, {2u, 3u, 4u, 6u, 7u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_select_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSPopUpButton *p2 = (NSPopUpButton *)[v nativeViewForNodeId:2u];
  EXPECT([p2 isKindOfClass:[NSPopUpButton class]]);
  EXPECT(p2.pullsDown == NO);
  EXPECT(p2.autoenablesItems == NO);
  EXPECT(p2.numberOfItems == 3);
  EXPECT(p2.indexOfSelectedItem == 2);
  EXPECT([p2.titleOfSelectedItem isEqualToString:@"Japan"]);
  EXPECT([p2 itemAtIndex:0].enabled == YES);
  EXPECT([p2 itemAtIndex:1].enabled == NO);
  EXPECT([p2 itemAtIndex:2].enabled == YES);
  EXPECT(p2.enabled == YES);
  EXPECT([p2 conformsToProtocol:@protocol(NvNativePointerView)]);
  EXPECT([(id<NvNativePointerView>)p2 nvOwnsNativePointer] == YES);
  p2.hidden = YES;
  EXPECT([(id<NvNativePointerView>)p2 nvOwnsNativePointer] == NO);
  p2.hidden = NO;
  EXPECT([(id<NvNativePointerView>)p2 nvOwnsNativePointer] == YES);
  NSView *p2Super = p2.superview;
  EXPECT(p2Super != nil);
  [p2 removeFromSuperview];
  EXPECT([(id<NvNativePointerView>)p2 nvOwnsNativePointer] == NO);
  [p2Super addSubview:p2];
  EXPECT([(id<NvNativePointerView>)p2 nvOwnsNativePointer] == YES);
  EXPECT(p2.contentTintColor != nil);
  EXPECT(p2.refusesFirstResponder == YES);
  EXPECT(std::abs(p2.layer.opacity - 0.75f) < 0.02f);
  EXPECT(std::abs(p2.alphaValue - 1.0) < 0.01);
  EXPECT([p2.accessibilityRole isEqualToString:NSAccessibilityPopUpButtonRole]);
  EXPECT([p2.accessibilityLabel isEqualToString:@"Country"]);
  EXPECT([p2.accessibilityValue isEqual:@"Japan"]);
  EXPECT(p2.accessibilityEnabled == YES);

  NSPopUpButton *p3 = (NSPopUpButton *)[v nativeViewForNodeId:3u];
  EXPECT([p3 isKindOfClass:[NSPopUpButton class]]);
  EXPECT(p3.indexOfSelectedItem == -1);
  EXPECT([p3.title isEqualToString:@"Choose..."]);
  EXPECT(p3.enabled == NO);
  EXPECT([p3 conformsToProtocol:@protocol(NvNativePointerView)]);
  EXPECT([(id<NvNativePointerView>)p3 nvOwnsNativePointer] == NO);
  EXPECT(p3.accessibilityEnabled == NO);
  EXPECT([p3.accessibilityValue isEqual:@"Choose..."]);

  NSPopUpButton *p5 = (NSPopUpButton *)[v nativeViewForNodeId:5u];
  EXPECT([p5 isKindOfClass:[NSPopUpButton class]] && p5.enabled == NO && p5.accessibilityEnabled == NO);

  NSPopUpButton *p6 = (NSPopUpButton *)[v nativeViewForNodeId:6u];
  EXPECT([p6 isKindOfClass:[NSPopUpButton class]] && p6.numberOfItems == 0);

  NSPopUpButton *p7 = (NSPopUpButton *)[v nativeViewForNodeId:7u];
  EXPECT([p7 isKindOfClass:[NSPopUpButton class]] && p7.enabled == NO);
  EXPECT(p7.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft);
  EXPECT(p2.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionLeftToRight);
}

struct RecordedSelectEvent {
  uint32_t node_id;
  uint32_t event_id;
  uint32_t index;
};

struct LiveSelectApp {
  static constexpr uint32_t kSelect = 2u;
  static constexpr uint32_t kComposite = 3u;
  static constexpr uint32_t kCompositeChild = 4u;
  static constexpr uint32_t kHiddenChildSelect = 5u;
  static constexpr uint32_t kHiddenChild = 6u;
  static constexpr uint32_t kAncestor = 7u;
  static constexpr uint32_t kAncestorChild = 8u;
  static constexpr uint32_t kSelfDestruct = 9u;

  enum class Step : uint8_t {
    Initial = 0,
    SyncSelection,
    UpdateOptionsResource,
    DisableSelect,
    EnableAndClearLabel,
    ToggleAncestorDisabledOn,
    ToggleAncestorDisabledOff,
    RemoveSelfDestruct,
    RemoveCompositeChild,
    ShowHiddenChild,
    RehideHiddenChild,
  };

  static inline LiveSelectApp *current = nullptr;
  static inline std::vector<RecordedSelectEvent> events;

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
    auto *app = new LiveSelectApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveSelectApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveSelectApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    Nv02FrameBuilder b(frame_id);

    if (app->step == Step::Initial) {
      declare_tables_with_select(b);
      b.define_resource(21u, Key64{NV_TABLE_SELECT_OPTIONS_RESOURCE_KIND}, encode_select_options({
          {"a", "Alpha", false},
          {"b", "Beta", true},
          {"c", "Gamma", false},
      }));
      b.create_nodes({1u, kSelect, kComposite, kCompositeChild, kHiddenChildSelect, kHiddenChild,
                      kAncestor, kAncestorChild, kSelfDestruct});

      std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SELECT_DEFAULTS), std::end(NV_TABLE_SELECT_DEFAULTS), row.begin());
      row[NV_TABLE_SELECT_EVENTS_WORD] = NV_SELECT_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_SELECT_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SELECT_OPTIONS, 21u) |
                         set_field(row, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(app->selected_index));
      b.patch(kSelectSlot, kSelect, m, row);
      b.set_string(kSelectSlot, kSelect, NV_TABLE_SELECT_PLACEHOLDER.word, "Pick letter");
      b.set_string(kSelectSlot, kSelect, NV_TABLE_SELECT_LABEL.word, "Letter");

      b.patch(kSelectSlot, kComposite, m, row);
      b.set_children(kComposite, {kCompositeChild});

      b.patch(kSelectSlot, kHiddenChildSelect, m, row);
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> hidden_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), hidden_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(hidden_lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), hidden_lay);
      b.set_children(kHiddenChildSelect, {kHiddenChild});

      b.patch(kSelectSlot, kAncestorChild, m, row);
      b.set_children(kAncestor, {kAncestorChild});

      b.patch(kSelectSlot, kSelfDestruct, m, row);

      b.set_children(1u, {kSelect, kComposite, kHiddenChildSelect, kAncestor, kSelfDestruct});
    } else if (app->step == Step::SyncSelection) {
      std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SELECT_DEFAULTS), std::end(NV_TABLE_SELECT_DEFAULTS), row.begin());
      row[NV_TABLE_SELECT_EVENTS_WORD] = NV_SELECT_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_SELECT_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SELECT_OPTIONS, 21u) |
                         set_field(row, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(app->selected_index));
      b.patch(kSelectSlot, kSelect, m, row);
      b.set_string(kSelectSlot, kSelect, NV_TABLE_SELECT_PLACEHOLDER.word, "Pick letter");
      b.set_string(kSelectSlot, kSelect, NV_TABLE_SELECT_LABEL.word, "Letter");
    } else if (app->step == Step::UpdateOptionsResource) {
      // Mutate resource 21 in place — `resource_id()` triggers re-sync without touching Select row.
      b.define_resource(21u, Key64{NV_TABLE_SELECT_OPTIONS_RESOURCE_KIND}, encode_select_options({
          {"x", "X-Ray", false},
          {"y", "Yankee", false},
      }));
    } else if (app->step == Step::DisableSelect) {
      std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SELECT_DEFAULTS), std::end(NV_TABLE_SELECT_DEFAULTS), row.begin());
      row[NV_TABLE_SELECT_EVENTS_WORD] = NV_SELECT_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_SELECT_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SELECT_OPTIONS, 21u) |
                         set_field(row, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(app->selected_index)) |
                         set_field(row, NV_TABLE_SELECT_DISABLED, 1u);
      b.patch(kSelectSlot, kSelect, m, row);
      b.set_string(kSelectSlot, kSelect, NV_TABLE_SELECT_LABEL.word, "Letter");
    } else if (app->step == Step::EnableAndClearLabel) {
      std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
      std::copy(std::begin(NV_TABLE_SELECT_DEFAULTS), std::end(NV_TABLE_SELECT_DEFAULTS), row.begin());
      row[NV_TABLE_SELECT_EVENTS_WORD] = NV_SELECT_EVENT_SET_CHANGE;
      const uint32_t m = (1u << NV_TABLE_SELECT_EVENTS_WORD) |
                         set_field(row, NV_TABLE_SELECT_OPTIONS, 21u) |
                         set_field(row, NV_TABLE_SELECT_SELECTED_INDEX, static_cast<uint32_t>(app->selected_index)) |
                         set_field(row, NV_TABLE_SELECT_DISABLED, 0u);
      b.patch(kSelectSlot, kSelect, m, row);
      b.set_string(kSelectSlot, kSelect, NV_TABLE_SELECT_LABEL.word, "");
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
      b.set_children(1u, {kSelect, kComposite, kHiddenChildSelect, kAncestor}).remove_nodes({kSelfDestruct});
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
    auto *app = static_cast<LiveSelectApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_SELECT_KEY) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        events.push_back(RecordedSelectEvent{nid, ev.event, ev.payload[0]});
        if (nid == kSelect && ev.event == NV_SELECT_EVENT_CHANGE && app->auto_sync) {
          app->selected_index = static_cast<int32_t>(ev.payload[0]);
          app->step = Step::SyncSelection;
          app->dirty = true;
        } else if (nid == kSelfDestruct && ev.event == NV_SELECT_EVENT_CHANGE) {
          app->step = Step::RemoveSelfDestruct;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveSelectApp::Step next) {
  LiveSelectApp::current->step = next;
  LiveSelectApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_select_events_snapback_resource_update_and_child_swaps() {
  LiveSelectApp::events.clear();
  RCTNvMacComponentView *v = make_select_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveSelectApp::get_interface surfaceId:96u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  NSPopUpButton *popUp = (NSPopUpButton *)[v nativeViewForNodeId:LiveSelectApp::kSelect];
  EXPECT([popUp isKindOfClass:[NSPopUpButton class]]);
  EXPECT(popUp.numberOfItems == 3);
  EXPECT(popUp.indexOfSelectedItem == -1);
  EXPECT([popUp.title isEqualToString:@"Pick letter"]);
  EXPECT(LiveSelectApp::events.empty());

  // 1. Selecting disabled option (index 1 = "Beta") dispatches ZERO events and snaps back to -1 placeholder.
  [popUp selectItemAtIndex:1];
  EXPECT([popUp sendAction:popUp.action to:popUp.target]);
  EXPECT(LiveSelectApp::events.empty());
  EXPECT(popUp.indexOfSelectedItem == -1);
  EXPECT([popUp.title isEqualToString:@"Pick letter"]);

  // 2. Rejected controlled selection (auto_sync = false) dispatches Change(2) and snaps back to -1 placeholder.
  LiveSelectApp::current->auto_sync = false;
  [popUp selectItemAtIndex:2];
  EXPECT([popUp sendAction:popUp.action to:popUp.target]);
  EXPECT(LiveSelectApp::events.size() == 1u);
  if (LiveSelectApp::events.size() == 1u) {
    EXPECT(LiveSelectApp::events[0].node_id == LiveSelectApp::kSelect);
    EXPECT(LiveSelectApp::events[0].event_id == NV_SELECT_EVENT_CHANGE);
    EXPECT(LiveSelectApp::events[0].index == 2u);
  }
  EXPECT(popUp.indexOfSelectedItem == -1);
  EXPECT([popUp.title isEqualToString:@"Pick letter"]);

  // 3. Accepted selection (auto_sync = true) updates NSPopUpButton to index 2 ("Gamma").
  LiveSelectApp::events.clear();
  LiveSelectApp::current->auto_sync = true;
  [popUp selectItemAtIndex:2];
  EXPECT([popUp sendAction:popUp.action to:popUp.target]);
  EXPECT(LiveSelectApp::events.size() == 1u && LiveSelectApp::events[0].index == 2u);
  EXPECT(popUp.indexOfSelectedItem == 2);
  EXPECT([popUp.titleOfSelectedItem isEqualToString:@"Gamma"]);
  EXPECT([popUp.title isEqualToString:@"Gamma"]);

  // 4. Rejected selection from index 2 -> 0 snaps back to index 2 ("Gamma") with zero recursion.
  LiveSelectApp::events.clear();
  LiveSelectApp::current->auto_sync = false;
  [popUp selectItemAtIndex:0];
  EXPECT([popUp sendAction:popUp.action to:popUp.target]);
  EXPECT(LiveSelectApp::events.size() == 1u && LiveSelectApp::events[0].index == 0u);
  EXPECT(popUp.indexOfSelectedItem == 2);

  // 5. In-place resource mutation updates menu items from 3 -> 2 ("X-Ray", "Yankee") and clamps out-of-bounds index 2 -> -1.
  LiveSelectApp::events.clear();
  step_live_app(v, LiveSelectApp::Step::UpdateOptionsResource);
  EXPECT(popUp.numberOfItems == 2);
  EXPECT([[popUp itemAtIndex:0].title isEqualToString:@"X-Ray"]);
  EXPECT([[popUp itemAtIndex:1].title isEqualToString:@"Yankee"]);
  EXPECT(popUp.indexOfSelectedItem == -1);
  EXPECT(LiveSelectApp::events.empty());

  // 6. Disabled guard blocks action dispatch; clearing label clears stale accessibilityLabel.
  LiveSelectApp::current->selected_index = 0;
  step_live_app(v, LiveSelectApp::Step::DisableSelect);
  EXPECT(!popUp.enabled);
  [popUp selectItemAtIndex:1];
  (void)[popUp sendAction:popUp.action to:popUp.target];
  EXPECT(LiveSelectApp::events.empty());
  EXPECT(popUp.indexOfSelectedItem == 0);
  EXPECT([popUp.accessibilityLabel isEqualToString:@"Letter"]);

  step_live_app(v, LiveSelectApp::Step::EnableAndClearLabel);
  EXPECT(popUp.enabled);
  EXPECT(popUp.accessibilityLabel == nil);

  // 6b. Dynamic frame N+1 ancestor Interaction::disabled toggle re-syncs child NSPopUpButton without touching child row.
  NSPopUpButton *ancChild = (NSPopUpButton *)[v nativeViewForNodeId:LiveSelectApp::kAncestorChild];
  EXPECT([ancChild isKindOfClass:[NSPopUpButton class]] && ancChild.enabled == YES && ancChild.accessibilityEnabled == YES);
  step_live_app(v, LiveSelectApp::Step::ToggleAncestorDisabledOn);
  EXPECT(ancChild.enabled == NO && ancChild.accessibilityEnabled == NO);
  step_live_app(v, LiveSelectApp::Step::ToggleAncestorDisabledOff);
  EXPECT(ancChild.enabled == YES && ancChild.accessibilityEnabled == YES);

  // 6c. Synchronous node removal inside Change dispatch leaves target invalidated without UAF on snapback.
  NSPopUpButton *selfDestruct = (NSPopUpButton *)[v nativeViewForNodeId:LiveSelectApp::kSelfDestruct];
  EXPECT([selfDestruct isKindOfClass:[NSPopUpButton class]]);
  [selfDestruct selectItemAtIndex:0];
  EXPECT([selfDestruct sendAction:selfDestruct.action to:selfDestruct.target]);
  EXPECT([v nativeViewForNodeId:LiveSelectApp::kSelfDestruct] == nil);
  EXPECT(selfDestruct.target == nil);
  EXPECT([(id<NvNativePointerView>)selfDestruct nvOwnsNativePointer] == NO);

  // 7. Visual children guard + dynamic child removal and display:none swaps.
  NSView *composite = [v nativeViewForNodeId:LiveSelectApp::kComposite];
  EXPECT([composite isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![composite isKindOfClass:[NSPopUpButton class]]);
  EXPECT([composite.accessibilityRole isEqualToString:NSAccessibilityPopUpButtonRole]);

  step_live_app(v, LiveSelectApp::Step::RemoveCompositeChild);
  EXPECT([[v nativeViewForNodeId:LiveSelectApp::kComposite] isKindOfClass:[NSPopUpButton class]]);

  EXPECT([[v nativeViewForNodeId:LiveSelectApp::kHiddenChildSelect] isKindOfClass:[NSPopUpButton class]]);
  step_live_app(v, LiveSelectApp::Step::ShowHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveSelectApp::kHiddenChildSelect] isKindOfClass:[NvAppleContainerView class]]);
  step_live_app(v, LiveSelectApp::Step::RehideHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveSelectApp::kHiddenChildSelect] isKindOfClass:[NSPopUpButton class]]);

  // 8. Clean teardown detaches target/action with zero UAF.
  [v.nvHost clearNativeNodeViews];
  EXPECT(popUp.target == nil);
  EXPECT(popUp.action == nullptr);
  window.contentView = nil;
}

/// Border-box size AppKit gives a `NSPopUpButton` holding `titles` as items, rounded up.
NSSize native_trigger_size(NSArray<NSString *> *titles) {
  NSPopUpButton *probe = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
  [probe addItemsWithTitles:titles];
  const NSSize fit = probe.fittingSize;
  return NSMakeSize(std::ceil(fit.width), std::ceil(fit.height));
}

void test_measure_leaf() {
  const auto plugin = nv::select::apple::make_select_view_component();
  EXPECT(plugin->has_leaf_measurer());

  static const char kSlab[] = "ChooseGermany\nUnited States of America";  // placeholder [0, 6), labels [6, 38)
  std::array<uint32_t, NV_TABLE_SELECT_WORDS> row{};
  std::memcpy(row.data(), NV_TABLE_SELECT_DEFAULTS, sizeof(row));
  NvLeafMeasureInput input{};
  input.known_width = std::numeric_limits<float>::quiet_NaN();
  input.known_height = std::numeric_limits<float>::quiet_NaN();
  input.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  input.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  input.row_words = row.data();
  input.row_word_count = NV_TABLE_SELECT_WORDS;
  input.text_slab = NvStrSlice{reinterpret_cast<const uint8_t *>(kSlab), sizeof(kSlab) - 1u};
  const auto min_w = static_cast<float>(NV_SELECT_MIN_WIDTH_PX);

  // No labels: the real control around one empty item, floored at the minimum width.
  const NSSize empty = native_trigger_size(@[ @"" ]);
  float w = 0.0f, h = 0.0f;
  EXPECT(plugin->measure_leaf(input, w, h));
  EXPECT(w == std::max(static_cast<float>(empty.width), min_w) && h == static_cast<float>(empty.height));

  // Every option label and the placeholder while unselected: the real control fitting the widest,
  // at AppKit's control height rather than the policy height.
  nv::testing::write_field_str(row.data(), NV_TABLE_SELECT_PLACEHOLDER, 0u, 6u);
  nv::testing::write_field_str(row.data(), NV_TABLE_SELECT_SIZING_LABELS, 6u, 32u);
  const NSSize native = native_trigger_size(@[ @"Germany", @"United States of America", @"Choose" ]);
  EXPECT(plugin->measure_leaf(input, w, h));
  EXPECT(w == static_cast<float>(native.width) && h == static_cast<float>(native.height));
  EXPECT(h > 0.0f && h != static_cast<float>(NV_SELECT_DEFAULT_HEIGHT_PX));

  // MinContent falls to the minimum width; definite space clamps.
  input.avail_width_kind = NV_AVAIL_SPACE_MIN_CONTENT;
  float mw = 0.0f, mh = 0.0f;
  EXPECT(plugin->measure_leaf(input, mw, mh) && mw == min_w && mh == h);
  input.avail_width_kind = NV_AVAIL_SPACE_DEFINITE;
  input.avail_width = 100.0f;
  EXPECT(plugin->measure_leaf(input, mw, mh) && mw == 100.0f);
  input.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;

  // Off the main thread AppKit cannot be asked: the shared content measure (no text measurer: the
  // minimum width) at the last native height.
  float bg_w = 0.0f, bg_h = 0.0f;
  bool bg_ok = false;
  std::thread([&] { bg_ok = plugin->measure_leaf(input, bg_w, bg_h); }).join();
  EXPECT(bg_ok && bg_w == min_w && bg_h == h);

  // Visual children must immediately defer (`false`).
  input.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  EXPECT(!plugin->measure_leaf(input, w, h));
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_measure_leaf();
    test_native_select_props_placeholder_disabled_opacity_focusable_and_a11y();
    test_live_select_events_snapback_resource_update_and_child_swaps();
    std::printf("apple_select_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
