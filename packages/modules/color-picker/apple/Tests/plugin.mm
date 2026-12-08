// Standalone Apple (`nv::color_picker_apple`) plugin verification:
// - Real `NSColorWell` mounted for standalone `nv.color_picker` syncing sRGB `value`,
//   `supports_alpha` (`well.supportsAlpha` on macOS 13+ and alpha clamping to `0xFF` when false),
//   Display-P3 -> sRGB conversion accuracy, `enabled` (table + `Interaction.disabled` + ancestor
//   subtree), RTL `userInterfaceLayoutDirection`, `refusesFirstResponder`, non-doubled
//   `Visual::opacity`, and accessibility (`NSAccessibilityColorWellRole`, label, hex value).
// - `measure_leaf` checks `NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN`, clamps width, and returns
//   positive dimensions from AppKit / `COLOR_PICKER_POLICY`.
// - User action dispatches `NV_COLOR_PICKER_EVENT_CHANGE` + `NV_COLOR_PICKER_EVENT_COMMIT` with
//   packed sRGB RGBA8888 in `payload[0]`.
// - Rejected controlled edit snaps `NSColorWell.color` back to `controlledColor` with zero recursion.
// - Synchronous self-destruct on dispatch, visual children swaps, and clean teardown with zero UAF.

#import <nv/color_picker/apple/plugin.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/color_picker/nv_color_picker_policy.generated.h>
#include <nv/color_picker/nv_color_picker_tables.generated.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <limits>
#include <vector>

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

constexpr uint8_t kColorPickerSlot = 29u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

constexpr uint32_t pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a = 255u) noexcept {
  return static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
         (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u);
}

uint32_t srgb_word(NSColor *color) {
  NSColor *srgb = [color colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  if (srgb == nil) return 0u;
  CGFloat r = 0.0, g = 0.0, b = 0.0, a = 1.0;
  [srgb getRed:&r green:&g blue:&b alpha:&a];
  auto u8 = [](CGFloat v) -> uint8_t {
    return static_cast<uint8_t>(std::lround(std::clamp(v, 0.0, 1.0) * 255.0));
  };
  return pack_rgba(u8(r), u8(g), u8(b), u8(a));
}

void declare_tables_with_color_picker(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_COLOR_PICKER_KEY},
      Key64{NV_TABLE_COLOR_PICKER_SCHEMA_HASH},
      kColorPickerSlot,
      NV_TABLE_COLOR_PICKER_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_COLOR_PICKER_FLAGS),
      NV_TABLE_COLOR_PICKER_DEFAULTS,
      NV_TABLE_COLOR_PICKER_WORD_EFFECTS,
      NV_TABLE_COLOR_PICKER_STR_WORDS,
      NV_TABLE_COLOR_PICKER_RESOURCE_WORDS,
      NV_TABLE_COLOR_PICKER_NAME,
      static_cast<uint8_t>(NV_TABLE_COLOR_PICKER_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_color_picker_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::color_picker::apple::make_color_picker_view_component()];
  return v;
}

void test_measure_leaf() {
  auto plugin = nv::color_picker::apple::make_color_picker_view_component();
  EXPECT(plugin->has_leaf_measurer());

  NvLeafMeasureInput input{};
  input.known_width = std::numeric_limits<float>::quiet_NaN();
  input.known_height = std::numeric_limits<float>::quiet_NaN();
  input.avail_width = std::numeric_limits<float>::quiet_NaN();
  input.avail_height = std::numeric_limits<float>::quiet_NaN();
  input.avail_width_kind = NV_AVAIL_SPACE_MAX_CONTENT;
  input.avail_height_kind = NV_AVAIL_SPACE_MAX_CONTENT;

  float w = 0.0f, h = 0.0f;
  EXPECT(plugin->measure_leaf(input, w, h));
  EXPECT(w > 0.0f && h > 0.0f);

  input.avail_width_kind = NV_AVAIL_SPACE_DEFINITE;
  input.avail_width = 24.0f;
  float clamped_w = 0.0f, clamped_h = 0.0f;
  EXPECT(plugin->measure_leaf(input, clamped_w, clamped_h));
  EXPECT(clamped_w <= 24.01f);

  // Visual children must immediately defer (`false`).
  input.flags = NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN;
  EXPECT(!plugin->measure_leaf(input, w, h));
}

void test_native_color_picker_props_alpha_disabled_opacity_focusable_rtl_and_a11y() {
  Nv02FrameBuilder b(1u);
  declare_tables_with_color_picker(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u});

  // Node 2: supports_alpha=true, semi-transparent blue, opacity=0.75, focusable=false, label="Accent".
  {
    std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
              std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_COLOR_PICKER_VALUE, pack_rgba(0x25, 0x63, 0xEB, 0x80)) |
                       set_field(row, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, 1u);
    b.patch(kColorPickerSlot, 2u, m, row);
    b.set_string(kColorPickerSlot, 2u, NV_TABLE_COLOR_PICKER_LABEL.word, "Accent");

    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
            set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.75f)), vis);

    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 2u,
            set_field(inter, NV_TABLE_INTERACTION_FOCUSABLE, 0u), inter);
  }

  // Node 3: supports_alpha=false with semi-transparent value -> alpha clamped to 0xFF; disabled=true.
  {
    std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
              std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), row.begin());
    const uint32_t m = set_field(row, NV_TABLE_COLOR_PICKER_VALUE, pack_rgba(0x10, 0xB9, 0x81, 0x40)) |
                       set_field(row, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, 0u) |
                       set_field(row, NV_TABLE_COLOR_PICKER_DISABLED, 1u);
    b.patch(kColorPickerSlot, 3u, m, row);
  }

  // Node 4 (disabled ancestor) -> Node 5 (child color picker).
  {
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 4u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
              std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), row.begin());
    b.patch(kColorPickerSlot, 5u, set_field(row, NV_TABLE_COLOR_PICKER_VALUE, pack_rgba(0xEF, 0x44, 0x44)), row);
    b.set_children(4u, {5u});
  }

  // Node 6: RTL layout direction + core Interaction.disabled=true.
  {
    std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> row{};
    std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
              std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), row.begin());
    b.patch(kColorPickerSlot, 6u, set_field(row, NV_TABLE_COLOR_PICKER_VALUE, pack_rgba(0x11, 0x22, 0x33)), row);
    std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
    std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_INTERACTION_KEY}), 6u,
            set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
    std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
    b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_LAYOUT_KEY}), 6u,
            set_field(lay, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL), lay);
  }

  b.set_children(1u, {2u, 3u, 4u, 6u});
  const std::vector<uint8_t> raw = b.finish();

  RCTNvMacComponentView *v = make_color_picker_view();
  EXPECT([v.nvHost submitNv02Frame:[NSData dataWithBytes:raw.data() length:raw.size()]]);

  NSColorWell *w2 = (NSColorWell *)[v nativeViewForNodeId:2u];
  EXPECT([w2 isKindOfClass:[NSColorWell class]]);
  EXPECT(srgb_word(w2.color) == pack_rgba(0x25, 0x63, 0xEB, 0x80));
  if (@available(macOS 13.0, *)) {
    EXPECT(w2.supportsAlpha == YES);
  }
  EXPECT(w2.enabled == YES);
  EXPECT(w2.refusesFirstResponder == YES);
  EXPECT(std::abs(w2.layer.opacity - 0.75f) < 0.02f);
  EXPECT(std::abs(w2.alphaValue - 1.0) < 0.01);
  EXPECT([w2.accessibilityRole isEqualToString:NSAccessibilityColorWellRole]);
  EXPECT([w2.accessibilityLabel isEqualToString:@"Accent"]);
  EXPECT([w2.accessibilityValue isEqual:@"#2563eb80"]);
  EXPECT(w2.accessibilityEnabled == YES);
  EXPECT(w2.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionLeftToRight);

  NSColorWell *w3 = (NSColorWell *)[v nativeViewForNodeId:3u];
  EXPECT([w3 isKindOfClass:[NSColorWell class]]);
  EXPECT(srgb_word(w3.color) == pack_rgba(0x10, 0xB9, 0x81, 0xFF));
  if (@available(macOS 13.0, *)) {
    EXPECT(w3.supportsAlpha == NO);
  }
  EXPECT(w3.enabled == NO);
  EXPECT(w3.accessibilityEnabled == NO);
  EXPECT([w3.accessibilityValue isEqual:@"#10b981"]);

  NSColorWell *w5 = (NSColorWell *)[v nativeViewForNodeId:5u];
  EXPECT([w5 isKindOfClass:[NSColorWell class]] && w5.enabled == NO && w5.accessibilityEnabled == NO);

  NSColorWell *w6 = (NSColorWell *)[v nativeViewForNodeId:6u];
  EXPECT([w6 isKindOfClass:[NSColorWell class]] && w6.enabled == NO);
  EXPECT(w6.userInterfaceLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft);
}

struct RecordedColorEvent {
  uint32_t node_id;
  uint32_t event_id;
  uint32_t rgba;
};

struct LiveColorPickerApp {
  static constexpr uint32_t kPicker = 2u;
  static constexpr uint32_t kComposite = 3u;
  static constexpr uint32_t kCompositeChild = 4u;
  static constexpr uint32_t kHiddenChildPicker = 5u;
  static constexpr uint32_t kHiddenChild = 6u;
  static constexpr uint32_t kAncestor = 7u;
  static constexpr uint32_t kAncestorChild = 8u;
  static constexpr uint32_t kSelfDestruct = 9u;

  enum class Step : uint8_t {
    Initial = 0,
    SyncValue,
    EnableAlpha,
    DisableAlpha,
    UpdateInactiveOpaqueWell,
    DisablePicker,
    EnableAndClearLabel,
    ToggleAncestorDisabledOn,
    ToggleAncestorDisabledOff,
    RemoveSelfDestruct,
    RemoveCompositeChild,
    ShowHiddenChild,
    RehideHiddenChild,
  };

  static constexpr uint32_t kSecondOpaque = 10u;

  static inline LiveColorPickerApp *current = nullptr;
  static inline std::vector<RecordedColorEvent> events;

  bool dirty = true;
  bool auto_sync = true;
  uint32_t color_word = pack_rgba(0x25, 0x63, 0xEB, 0xFF);
  bool supports_alpha = false;
  Step step = Step::Initial;
  std::vector<uint8_t> frame;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveColorPickerApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveColorPickerApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveColorPickerApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    Nv02FrameBuilder b(frame_id);

    const uint32_t ev_mask = NV_COLOR_PICKER_EVENT_SET_CHANGE | NV_COLOR_PICKER_EVENT_SET_COMMIT;

    if (app->step == Step::Initial) {
      declare_tables_with_color_picker(b);
      b.create_nodes({1u, kPicker, kComposite, kCompositeChild, kHiddenChildPicker, kHiddenChild,
                      kAncestor, kAncestorChild, kSelfDestruct, kSecondOpaque});

      std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
                std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_COLOR_PICKER_EVENTS_WORD] = ev_mask;
      const uint32_t m = (1u << NV_TABLE_COLOR_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_COLOR_PICKER_VALUE, app->color_word) |
                         set_field(row, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, app->supports_alpha ? 1u : 0u);
      b.patch(kColorPickerSlot, kPicker, m, row);
      b.set_string(kColorPickerSlot, kPicker, NV_TABLE_COLOR_PICKER_LABEL.word, "Fill");

      b.patch(kColorPickerSlot, kComposite, m, row);
      b.set_children(kComposite, {kCompositeChild});

      b.patch(kColorPickerSlot, kHiddenChildPicker, m, row);
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> hidden_lay{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), hidden_lay.begin());
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kHiddenChild,
              set_field(hidden_lay, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE), hidden_lay);
      b.set_children(kHiddenChildPicker, {kHiddenChild});

      b.patch(kColorPickerSlot, kAncestorChild, m, row);
      b.set_children(kAncestor, {kAncestorChild});

      b.patch(kColorPickerSlot, kSelfDestruct, m, row);

      std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> opaque_row{};
      std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
                std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), opaque_row.begin());
      opaque_row[NV_TABLE_COLOR_PICKER_EVENTS_WORD] = ev_mask;
      const uint32_t om = (1u << NV_TABLE_COLOR_PICKER_EVENTS_WORD) |
                          set_field(opaque_row, NV_TABLE_COLOR_PICKER_VALUE, pack_rgba(0xAA, 0x22, 0x44, 0xFF)) |
                          set_field(opaque_row, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, 0u);
      b.patch(kColorPickerSlot, kSecondOpaque, om, opaque_row);

      b.set_children(1u, {kPicker, kComposite, kHiddenChildPicker, kAncestor, kSelfDestruct, kSecondOpaque});
    } else if (app->step == Step::SyncValue || app->step == Step::EnableAlpha || app->step == Step::DisableAlpha) {
      if (app->step == Step::EnableAlpha) app->supports_alpha = true;
      if (app->step == Step::DisableAlpha) app->supports_alpha = false;
      std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
                std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_COLOR_PICKER_EVENTS_WORD] = ev_mask;
      const uint32_t m = (1u << NV_TABLE_COLOR_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_COLOR_PICKER_VALUE, app->color_word) |
                         set_field(row, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, app->supports_alpha ? 1u : 0u);
      b.patch(kColorPickerSlot, kPicker, m, row);
      b.set_string(kColorPickerSlot, kPicker, NV_TABLE_COLOR_PICKER_LABEL.word, "Fill");
    } else if (app->step == Step::UpdateInactiveOpaqueWell) {
      std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> opaque_row{};
      std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
                std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), opaque_row.begin());
      opaque_row[NV_TABLE_COLOR_PICKER_EVENTS_WORD] = ev_mask;
      const uint32_t om = (1u << NV_TABLE_COLOR_PICKER_EVENTS_WORD) |
                          set_field(opaque_row, NV_TABLE_COLOR_PICKER_VALUE, pack_rgba(0x11, 0x99, 0x55, 0xFF)) |
                          set_field(opaque_row, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, 0u);
      b.patch(kColorPickerSlot, kSecondOpaque, om, opaque_row);
    } else if (app->step == Step::DisablePicker) {
      std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
                std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_COLOR_PICKER_EVENTS_WORD] = ev_mask;
      const uint32_t m = (1u << NV_TABLE_COLOR_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_COLOR_PICKER_VALUE, app->color_word) |
                         set_field(row, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, app->supports_alpha ? 1u : 0u) |
                         set_field(row, NV_TABLE_COLOR_PICKER_DISABLED, 1u);
      b.patch(kColorPickerSlot, kPicker, m, row);
      b.set_string(kColorPickerSlot, kPicker, NV_TABLE_COLOR_PICKER_LABEL.word, "Fill");
    } else if (app->step == Step::EnableAndClearLabel) {
      std::array<uint32_t, NV_TABLE_COLOR_PICKER_WORDS> row{};
      std::copy(std::begin(NV_TABLE_COLOR_PICKER_DEFAULTS),
                std::end(NV_TABLE_COLOR_PICKER_DEFAULTS), row.begin());
      row[NV_TABLE_COLOR_PICKER_EVENTS_WORD] = ev_mask;
      const uint32_t m = (1u << NV_TABLE_COLOR_PICKER_EVENTS_WORD) |
                         set_field(row, NV_TABLE_COLOR_PICKER_VALUE, app->color_word) |
                         set_field(row, NV_TABLE_COLOR_PICKER_SUPPORTS_ALPHA, app->supports_alpha ? 1u : 0u) |
                         set_field(row, NV_TABLE_COLOR_PICKER_DISABLED, 0u);
      b.patch(kColorPickerSlot, kPicker, m, row);
      b.set_string(kColorPickerSlot, kPicker, NV_TABLE_COLOR_PICKER_LABEL.word, "");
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
      b.set_children(1u, {kPicker, kComposite, kHiddenChildPicker, kAncestor, kSecondOpaque}).remove_nodes({kSelfDestruct});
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
    auto *app = static_cast<LiveColorPickerApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_COLOR_PICKER_KEY) {
        const uint32_t nid = ev.node & 0x00FFFFFFu;
        events.push_back(RecordedColorEvent{nid, ev.event, ev.payload[0]});
        if (nid == kPicker && ev.event == NV_COLOR_PICKER_EVENT_CHANGE && app->auto_sync) {
          app->color_word = ev.payload[0];
          app->step = Step::SyncValue;
          app->dirty = true;
        } else if (nid == kSelfDestruct && ev.event == NV_COLOR_PICKER_EVENT_CHANGE) {
          app->step = Step::RemoveSelfDestruct;
          app->dirty = true;
        }
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void step_live_app(RCTNvMacComponentView *v, LiveColorPickerApp::Step next) {
  LiveColorPickerApp::current->step = next;
  LiveColorPickerApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"step" onNodeId:1u];
}

void test_live_color_picker_events_alpha_p3_snapback_and_child_swaps() {
  LiveColorPickerApp::events.clear();
  RCTNvMacComponentView *v = make_color_picker_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 320.0, 240.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 320.0, 240.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveColorPickerApp::get_interface surfaceId:99u]);
  [v.nvHost updateSurfaceWidth:320.0f height:240.0f scaleFactor:1.0f];

  NSColorWell *well = (NSColorWell *)[v nativeViewForNodeId:LiveColorPickerApp::kPicker];
  EXPECT([well isKindOfClass:[NSColorWell class]]);
  EXPECT(srgb_word(well.color) == pack_rgba(0x25, 0x63, 0xEB, 0xFF));
  EXPECT(LiveColorPickerApp::events.empty());

  // 1. With supports_alpha=false, picking a semi-transparent color clamps alpha to 0xFF and emits Change + Commit.
  well.color = [NSColor colorWithSRGBRed:0x10 / 255.0 green:0xB9 / 255.0 blue:0x81 / 255.0 alpha:0.25];
  EXPECT([well sendAction:well.action to:well.target]);
  EXPECT(LiveColorPickerApp::events.size() == 2u);
  if (LiveColorPickerApp::events.size() == 2u) {
    EXPECT(LiveColorPickerApp::events[0].node_id == LiveColorPickerApp::kPicker);
    EXPECT(LiveColorPickerApp::events[0].event_id == NV_COLOR_PICKER_EVENT_CHANGE);
    EXPECT(LiveColorPickerApp::events[0].rgba == pack_rgba(0x10, 0xB9, 0x81, 0xFF));
    EXPECT(LiveColorPickerApp::events[1].event_id == NV_COLOR_PICKER_EVENT_COMMIT);
    EXPECT(LiveColorPickerApp::events[1].rgba == pack_rgba(0x10, 0xB9, 0x81, 0xFF));
  }
  EXPECT(srgb_word(well.color) == pack_rgba(0x10, 0xB9, 0x81, 0xFF));

  // 2. Enable supports_alpha and pick a Display-P3 semi-transparent color -> converts accurately to sRGB with alpha.
  LiveColorPickerApp::events.clear();
  step_live_app(v, LiveColorPickerApp::Step::EnableAlpha);
  NSColor *p3Color = [NSColor colorWithDisplayP3Red:0.8 green:0.2 blue:0.4 alpha:0.5];
  const uint32_t expectedP3Srgb = srgb_word(p3Color);
  well.color = p3Color;
  EXPECT([well sendAction:well.action to:well.target]);
  EXPECT(LiveColorPickerApp::events.size() == 2u);
  if (LiveColorPickerApp::events.size() == 2u) {
    EXPECT(LiveColorPickerApp::events[0].rgba == expectedP3Srgb);
    EXPECT((LiveColorPickerApp::events[0].rgba >> 24u) == 128u);
  }

  // 3. Rejected controlled edit (auto_sync = false) emits Change + Commit and snaps well.color back.
  LiveColorPickerApp::events.clear();
  LiveColorPickerApp::current->auto_sync = false;
  well.color = [NSColor colorWithSRGBRed:1.0 green:0.0 blue:0.0 alpha:1.0];
  EXPECT([well sendAction:well.action to:well.target]);
  EXPECT(LiveColorPickerApp::events.size() == 2u);
  EXPECT(LiveColorPickerApp::events[0].rgba == pack_rgba(0xFF, 0x00, 0x00, 0xFF));
  EXPECT(srgb_word(well.color) == expectedP3Srgb);

  // 3b. Live NSColorPanel open: two-well showsAlpha isolation, deactivation Commit flush, and panel-close Commit flush.
  {
    NSColorWell *well2 = (NSColorWell *)[v nativeViewForNodeId:LiveColorPickerApp::kSecondOpaque];
    EXPECT([well2 isKindOfClass:[NSColorWell class]]);
    NSColorPanel *panel = [NSColorPanel sharedColorPanel];
    [panel orderFront:nil];
    [well activate:YES];
    EXPECT(well.active == YES);
    EXPECT(panel.showsAlpha == YES);

    // Updating inactive opaque well2 must NOT clobber active well's showsAlpha == YES.
    step_live_app(v, LiveColorPickerApp::Step::UpdateInactiveOpaqueWell);
    EXPECT(panel.showsAlpha == YES);

    // While panel is live & visible, action emits ONLY Change (defers Commit until deactivate/close).
    LiveColorPickerApp::events.clear();
    LiveColorPickerApp::current->auto_sync = true;
    well.color = [NSColor colorWithSRGBRed:0.1 green:0.4 blue:0.9 alpha:0.5];
    EXPECT([well sendAction:well.action to:well.target]);
    EXPECT(LiveColorPickerApp::events.size() == 1u);
    if (LiveColorPickerApp::events.size() == 1u) {
      EXPECT(LiveColorPickerApp::events[0].event_id == NV_COLOR_PICKER_EVENT_CHANGE);
    }
    const uint32_t draggedColor = srgb_word(well.color);
    EXPECT((draggedColor >> 24u) == 128u);

    // Switching to well2 deactivates well -> flushes Commit ONCE and updates panel.showsAlpha to NO.
    [well2 activate:YES];
    EXPECT(well.active == NO);
    EXPECT(well2.active == YES);
    EXPECT(panel.showsAlpha == NO);
    EXPECT(LiveColorPickerApp::events.size() == 2u);
    if (LiveColorPickerApp::events.size() == 2u) {
      EXPECT(LiveColorPickerApp::events[1].event_id == NV_COLOR_PICKER_EVENT_COMMIT);
      EXPECT(LiveColorPickerApp::events[1].rgba == draggedColor);
    }

    // Closing panel afterwards must NOT emit a spurious Commit for inactive `well`.
    LiveColorPickerApp::events.clear();
    [[NSNotificationCenter defaultCenter] postNotificationName:NSWindowWillCloseNotification object:panel];
    EXPECT(LiveColorPickerApp::events.empty());

    // Reactivate `well`, emit a live drag Change, then close panel -> flushes Commit ONCE and detaches observer.
    [well activate:YES];
    EXPECT(panel.showsAlpha == YES);
    well.color = [NSColor colorWithSRGBRed:0.7 green:0.3 blue:0.2 alpha:0.5];
    EXPECT([well sendAction:well.action to:well.target]);
    EXPECT(LiveColorPickerApp::events.size() == 1u &&
           LiveColorPickerApp::events[0].event_id == NV_COLOR_PICKER_EVENT_CHANGE);
    const uint32_t closedColor = srgb_word(well.color);
    [[NSNotificationCenter defaultCenter] postNotificationName:NSWindowWillCloseNotification object:panel];
    EXPECT(LiveColorPickerApp::events.size() == 2u &&
           LiveColorPickerApp::events[1].event_id == NV_COLOR_PICKER_EVENT_COMMIT &&
           LiveColorPickerApp::events[1].rgba == closedColor);
    // Second close notification fires ZERO extra commits.
    [[NSNotificationCenter defaultCenter] postNotificationName:NSWindowWillCloseNotification object:panel];
    EXPECT(LiveColorPickerApp::events.size() == 2u);
    [well deactivate];
    [well2 deactivate];
    [panel orderOut:nil];

    // 3c. Transitioning supports_alpha: true -> false visually strips semi-transparent alpha on well.color to 0xFF!
    EXPECT((srgb_word(well.color) >> 24u) == 128u);
    step_live_app(v, LiveColorPickerApp::Step::DisableAlpha);
    EXPECT((srgb_word(well.color) >> 24u) == 0xFFu);
    if (@available(macOS 13.0, *)) {
      EXPECT(well.supportsAlpha == NO);
    }
    LiveColorPickerApp::current->auto_sync = false;
  }

  const uint32_t lockedColor = srgb_word(well.color);

  // 4. Disabled guard blocks action dispatch; clearing label clears stale accessibilityLabel.
  EXPECT(nv::apple::owns_native_pointer(well));
  EXPECT(!nv::apple::owns_continuous_drag(well));
  LiveColorPickerApp::events.clear();
  step_live_app(v, LiveColorPickerApp::Step::DisablePicker);
  EXPECT(!well.enabled);
  EXPECT(!nv::apple::owns_native_pointer(well));
  well.color = [NSColor colorWithSRGBRed:0.0 green:1.0 blue:0.0 alpha:1.0];
  (void)[well sendAction:well.action to:well.target];
  EXPECT(LiveColorPickerApp::events.empty());
  EXPECT(srgb_word(well.color) == lockedColor);
  EXPECT([well.accessibilityLabel isEqualToString:@"Fill"]);

  step_live_app(v, LiveColorPickerApp::Step::EnableAndClearLabel);
  EXPECT(well.enabled);
  EXPECT(nv::apple::owns_native_pointer(well));
  EXPECT(well.accessibilityLabel == nil);

  // 4b. Dynamic ancestor Interaction::disabled toggle re-syncs child NSColorWell.
  NSColorWell *ancChild = (NSColorWell *)[v nativeViewForNodeId:LiveColorPickerApp::kAncestorChild];
  EXPECT([ancChild isKindOfClass:[NSColorWell class]] && ancChild.enabled == YES);
  step_live_app(v, LiveColorPickerApp::Step::ToggleAncestorDisabledOn);
  EXPECT(ancChild.enabled == NO && ancChild.accessibilityEnabled == NO);
  step_live_app(v, LiveColorPickerApp::Step::ToggleAncestorDisabledOff);
  EXPECT(ancChild.enabled == YES && ancChild.accessibilityEnabled == YES);

  // 4c. Synchronous node removal inside Change dispatch leaves target invalidated without UAF.
  NSColorWell *selfDestruct = (NSColorWell *)[v nativeViewForNodeId:LiveColorPickerApp::kSelfDestruct];
  EXPECT([selfDestruct isKindOfClass:[NSColorWell class]]);
  selfDestruct.color = [NSColor colorWithSRGBRed:0.2 green:0.8 blue:0.3 alpha:1.0];
  EXPECT([selfDestruct sendAction:selfDestruct.action to:selfDestruct.target]);
  EXPECT([v nativeViewForNodeId:LiveColorPickerApp::kSelfDestruct] == nil);
  EXPECT(selfDestruct.target == nil);

  // 5. Visual children guard + dynamic child removal and display:none swaps.
  NSView *composite = [v nativeViewForNodeId:LiveColorPickerApp::kComposite];
  EXPECT([composite isKindOfClass:[NvAppleContainerView class]]);
  EXPECT(![composite isKindOfClass:[NSColorWell class]]);
  EXPECT(!nv::apple::owns_native_pointer(composite));
  EXPECT([composite.accessibilityRole isEqualToString:NSAccessibilityColorWellRole]);

  step_live_app(v, LiveColorPickerApp::Step::RemoveCompositeChild);
  EXPECT([[v nativeViewForNodeId:LiveColorPickerApp::kComposite] isKindOfClass:[NSColorWell class]]);

  EXPECT([[v nativeViewForNodeId:LiveColorPickerApp::kHiddenChildPicker] isKindOfClass:[NSColorWell class]]);
  step_live_app(v, LiveColorPickerApp::Step::ShowHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveColorPickerApp::kHiddenChildPicker] isKindOfClass:[NvAppleContainerView class]]);
  step_live_app(v, LiveColorPickerApp::Step::RehideHiddenChild);
  EXPECT([[v nativeViewForNodeId:LiveColorPickerApp::kHiddenChildPicker] isKindOfClass:[NSColorWell class]]);

  // 6. Clean teardown detaches target/action with zero UAF.
  [v.nvHost clearNativeNodeViews];
  EXPECT(well.target == nil);
  EXPECT(well.action == nullptr);
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_measure_leaf();
    test_native_color_picker_props_alpha_disabled_opacity_focusable_rtl_and_a11y();
    test_live_color_picker_events_alpha_p3_snapback_and_child_swaps();
    std::printf("apple_color_picker_plugin_test: %s (%d failure(s))\n",
                g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
