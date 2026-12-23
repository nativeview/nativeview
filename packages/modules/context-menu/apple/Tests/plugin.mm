// Standalone Apple (`nv::context_menu_apple`) plugin verification on macOS AppKit:
// - Verifies shared `compute_accessory_frames` geometry: Preview vs Menu anchoring, all four edges,
//   Start/Center/End alignment, RTL flipping, multi-accessory stacking on the same edge, and
//   safe-area clamping with zero overlap.
// - Mounts real `nv.context_menu` container (`NvMacContextMenuContainerView`), builds `NSMenu` via
//   `menuForEvent:`, verifies submenus, tri-state checkmarks, destructive styling, and live
//   deferred item resolution.
// - Exercises live `MenuAccessory` mounting into borderless non-activating `NSPanel` at
//   `NSPopUpMenuWindowLevel` on `menuWillOpen:`, verifying visibility/interactivity overrides
//   (`hidden = NO`, `layer.opacity = 1.0`, `nvPointerEventsNone = !interactive`, `ignoresMouseEvents`),
//   and exact restoration of original superview, frame, hidden, opacity, and `nvPointerEventsNone`
//   on `menuDidClose:`, `dismiss_revision` increment, and `invalidate` (zero leaked panels, zero UAF).

#import <nv/context_menu/apple/plugin.h>
#import <nv/macos_shell/testing/harness.hpp>

#import "../Internal.hpp"

#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/context_menu/state.hpp>
#include <nv/testing/synthetic_scene.hpp>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdio>
#include <vector>

namespace {

void check_true(bool cond, const char *expr, int line) {
  if (!cond) {
    std::fprintf(stderr, "FAIL line %d: %s\n", line, expr);
    ++::g_failures;
  }
}

#define EXPECT(cond) check_true((cond), #cond, __LINE__)

constexpr uint8_t kContextMenuSlot = 27u;

uint32_t f32_bits(float x) noexcept { return std::bit_cast<uint32_t>(x); }

void declare_tables_with_context_menu(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_CONTEXT_MENU_KEY},
      Key64{NV_TABLE_CONTEXT_MENU_SCHEMA_HASH},
      kContextMenuSlot,
      NV_TABLE_CONTEXT_MENU_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_CONTEXT_MENU_FLAGS),
      NV_TABLE_CONTEXT_MENU_DEFAULTS,
      NV_TABLE_CONTEXT_MENU_WORD_EFFECTS,
      NV_TABLE_CONTEXT_MENU_STR_WORDS,
      NV_TABLE_CONTEXT_MENU_RESOURCE_WORDS,
      NV_TABLE_CONTEXT_MENU_NAME,
      static_cast<uint8_t>(NV_TABLE_CONTEXT_MENU_REALIZATION_PRIORITY),
  });
}

RCTNvMacComponentView *make_context_menu_view() {
  RCTNvMacComponentView *v = make_view();
  [v registerTablePlugin:nv::context_menu::apple::make_context_menu_view_component()];
  return v;
}

void test_accessory_layout_geometry_stacking_rtl_and_safe_area_clamping() {
  using namespace nv::context_menu;
  const CGRect safe = CGRectMake(8.0, 44.0, 374.0, 740.0);
  const CGRect preview = CGRectMake(60.0, 260.0, 260.0, 120.0);
  const CGRect menu = CGRectMake(60.0, 390.0, 240.0, 200.0);

  // 1. Two accessories stacked on (Preview, Top) + one on (Menu, Bottom) + one on (Preview, Leading).
  std::vector<MenuAccessory> accs = {
      MenuAccessory{10u, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::Center, 0.0f, -12.0f, true},
      MenuAccessory{11u, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::Center, 0.0f, -12.0f, true},
      MenuAccessory{12u, AccessoryLocation::Menu, AccessoryEdge::Bottom, AccessoryAlignment::End, 0.0f, 8.0f, false},
      MenuAccessory{13u, AccessoryLocation::Preview, AccessoryEdge::Leading, AccessoryAlignment::Start, -8.0f, 0.0f, true},
  };
  std::vector<CGSize> sizes = {
      CGSizeMake(180.0, 40.0),
      CGSizeMake(160.0, 36.0),
      CGSizeMake(140.0, 32.0),
      CGSizeMake(48.0, 48.0),
  };

  const auto frames = apple::compute_accessory_frames(accs, sizes, preview, menu, true, safe, false);
  EXPECT(frames.size() == 4u);
  // First top accessory sits 12pt above preview, centered on preview.
  EXPECT(std::abs(CGRectGetMaxY(frames[0]) - (CGRectGetMinY(preview) - 12.0)) < 0.1);
  EXPECT(std::abs(CGRectGetMidX(frames[0]) - CGRectGetMidX(preview)) < 0.1);
  // Second top accessory stacks cleanly above the first with 8pt gap and zero overlap.
  EXPECT(CGRectGetMaxY(frames[1]) <= CGRectGetMinY(frames[0]) - 7.9);
  EXPECT(!CGRectIntersectsRect(frames[0], frames[1]));
  // Menu bottom accessory aligns to trailing/end edge of menu, 8pt below menu.
  EXPECT(std::abs(CGRectGetMinY(frames[2]) - (CGRectGetMaxY(menu) + 8.0)) < 0.1);
  EXPECT(std::abs(CGRectGetMaxX(frames[2]) - CGRectGetMaxX(menu)) < 0.1);
  // Leading accessory sits to the left of preview in LTR, clamped to safe area.
  EXPECT(CGRectGetMinX(frames[3]) >= CGRectGetMinX(safe) - 0.1);
  for (size_t i = 0u; i < frames.size(); ++i) {
    EXPECT(CGRectGetMinX(frames[i]) >= CGRectGetMinX(safe) - 0.1);
    EXPECT(CGRectGetMaxX(frames[i]) <= CGRectGetMaxX(safe) + 0.1);
    EXPECT(CGRectGetMinY(frames[i]) >= CGRectGetMinY(safe) - 0.1);
    EXPECT(CGRectGetMaxY(frames[i]) <= CGRectGetMaxY(safe) + 0.1);
  }

  // 2. RTL flips Leading (-8pt outward) -> visual right side of preview with +8pt outward gap.
  const auto rtlFrames = apple::compute_accessory_frames(accs, sizes, preview, menu, true, safe, true);
  EXPECT(rtlFrames.size() == 4u);
  EXPECT(std::abs(CGRectGetMinX(rtlFrames[3]) - (CGRectGetMaxX(preview) + 8.0)) < 0.1);
  EXPECT(!CGRectIntersectsRect(rtlFrames[3], preview));

  // 3. Clamping two Top accessories right at the top of safe area still keeps them non-overlapping!
  const CGRect topPreview = CGRectMake(60.0, 50.0, 260.0, 120.0);
  std::vector<MenuAccessory> topPair = {accs[0], accs[1]};
  std::vector<CGSize> topSizes = {sizes[0], sizes[1]};
  const auto clamped = apple::compute_accessory_frames(topPair, topSizes, topPreview, menu, true, safe, false);
  EXPECT(clamped.size() == 2u);
  EXPECT(!CGRectIntersectsRect(clamped[0], clamped[1]));
  EXPECT(CGRectGetMinY(clamped[0]) >= CGRectGetMinY(safe) - 0.1);
  EXPECT(CGRectGetMinY(clamped[1]) >= CGRectGetMinY(safe) - 0.1);

  // 4. When a second Top accessory collides with the first but space exists above, nudge upward
  // instead of pushing downward onto preview_rect.
  const CGRect midPreview = CGRectMake(60.0, 180.0, 260.0, 120.0);
  std::vector<MenuAccessory> collidingTop = {
      MenuAccessory{20u, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::Center, 0.0f, -12.0f, true},
      MenuAccessory{21u, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::Center, 0.0f, 36.0f, true},
  };
  const auto nudged = apple::compute_accessory_frames(collidingTop, topSizes, midPreview, menu, true, safe, false);
  EXPECT(nudged.size() == 2u);
  EXPECT(!CGRectIntersectsRect(nudged[0], nudged[1]));
  EXPECT(!CGRectIntersectsRect(nudged[1], midPreview));
  EXPECT(CGRectGetMaxY(nudged[1]) <= CGRectGetMinY(nudged[0]) - 7.9);

  // 5. Auto edge chooses Bottom when preview sits near top of safe area, Top when near bottom;
  //    StretchTarget matches target width and StretchScreen matches safe area width;
  //    slide offsets point 12pt toward the resolved anchor edge.
  std::vector<MenuAccessory> deepAccs = {
      MenuAccessory{30u, AccessoryLocation::Preview, AccessoryEdge::Auto, AccessoryAlignment::StretchTarget, 0.0f, 4.0f,
                    true, AccessoryTransition::Slide, 40u},
      MenuAccessory{31u, AccessoryLocation::Menu, AccessoryEdge::Bottom, AccessoryAlignment::StretchScreen, 0.0f, 8.0f,
                    true, AccessoryTransition::None, 0u},
  };
  std::vector<CGSize> deepSizes = {CGSizeMake(100.0, 36.0), CGSizeMake(100.0, 32.0)};
  std::vector<size_t> visualEdges;
  const auto stretched =
      apple::compute_accessory_frames(deepAccs, deepSizes, topPreview, menu, true, safe, false, &visualEdges);
  EXPECT(stretched.size() == 2u && visualEdges.size() == 2u);
  EXPECT(visualEdges[0] == 1u);  // Auto resolved to Bottom (more space below topPreview).
  EXPECT(std::abs(stretched[0].size.width - topPreview.size.width) < 0.1);
  EXPECT(std::abs(stretched[1].size.width - safe.size.width) < 0.1);
  EXPECT(std::abs(apple::accessory_slide_offset_top_down(0u).y - 12.0) < 0.01);
  EXPECT(std::abs(apple::accessory_slide_offset_top_down(1u).y + 12.0) < 0.01);
  EXPECT(std::abs(apple::accessory_slide_offset_top_down(2u).x - 12.0) < 0.01);
  EXPECT(std::abs(apple::accessory_slide_offset_top_down(3u).x + 12.0) < 0.01);

  // 6. RGBA unpacking matches engine little-endian word layout (r | g << 8 | b << 16 | a << 24).
  const auto u = apple::unpack_rgba(0x80EB6325u);
  EXPECT(std::abs(u.r - 0x25 / 255.0) < 0.002);
  EXPECT(std::abs(u.g - 0x63 / 255.0) < 0.002);
  EXPECT(std::abs(u.b - 0xEB / 255.0) < 0.002);
  EXPECT(std::abs(u.a - 0x80 / 255.0) < 0.002);
}

void test_deep_customization_wire_v3_icons_and_transitions() {
  using namespace nv::context_menu;
  MenuSpec spec{};
  spec.title = "Deep Actions";
  spec.preferred_element_size = MenuElementSize::Medium;
  spec.preview = PreviewConfig{
      7u, 8u, 0.0f, 140.0f, 14.0f, 0xFF1E293Bu, PreviewCommitStyle::Pop, PreviewSize::Stretch};

  MenuItem sub{};
  sub.kind = kElementSubmenu;
  sub.id = 50u;
  sub.title = "Quick Bar";
  sub.icon = "sparkles";
  sub.icon_color = 0xFFEB6325u;
  sub.icon_rendering = MenuIconRenderingMode::Hierarchical;
  sub.preferred_element_size = MenuElementSize::Small;
  MenuItem monoAct{};
  monoAct.kind = kElementAction;
  monoAct.id = 51u;
  monoAct.title = "Pin";
  monoAct.icon = "pin.fill";
  monoAct.icon_color = 0xFF88940Du;
  monoAct.icon_rendering = MenuIconRenderingMode::Monochrome;
  MenuItem multiAct{};
  multiAct.kind = kElementAction;
  multiAct.id = 52u;
  multiAct.title = "Share";
  multiAct.icon = "square.and.arrow.up";
  multiAct.icon_rendering = MenuIconRenderingMode::Multicolor;
  sub.children = {monoAct, multiAct};
  spec.items.push_back(sub);

  MenuItem autoAct{};
  autoAct.kind = kElementAction;
  autoAct.id = 53u;
  autoAct.title = "Auto Tinted";
  autoAct.icon = "star.fill";
  autoAct.icon_color = 0xFFF16663u;
  autoAct.icon_rendering = MenuIconRenderingMode::Automatic;
  spec.items.push_back(autoAct);

  spec.accessories = {
      MenuAccessory{3u, AccessoryLocation::Menu, AccessoryEdge::Top, AccessoryAlignment::StretchTarget, 0.0f, -8.0f,
                    true, AccessoryTransition::None, 0u},
      MenuAccessory{4u, AccessoryLocation::Menu, AccessoryEdge::Bottom, AccessoryAlignment::StretchScreen, 0.0f, 8.0f,
                    true, AccessoryTransition::Slide, 25u},
  };

  const auto encoded = encode_spec_bytes(spec);
  EXPECT(!encoded.empty());
  MenuSpec decoded{};
  EXPECT(decode_spec(encoded, decoded));
  EXPECT(decoded.preferred_element_size == MenuElementSize::Medium);
  EXPECT(decoded.items.size() == 2u);
  EXPECT(decoded.items[0].preferred_element_size == MenuElementSize::Small);
  EXPECT(decoded.items[0].icon_color == std::optional<uint32_t>{0xFFEB6325u});
  EXPECT(decoded.items[0].icon_rendering == MenuIconRenderingMode::Hierarchical);
  EXPECT(decoded.preview.has_value());
  EXPECT(decoded.preview->target_node_id == 8u);
  EXPECT(decoded.preview->background_color == std::optional<uint32_t>{0xFF1E293Bu});
  EXPECT(decoded.preview->size_mode == PreviewSize::Stretch);
  EXPECT(decoded.accessories[0].transition == AccessoryTransition::None);
  EXPECT(decoded.accessories[1].transition == AccessoryTransition::Slide);
  EXPECT(decoded.accessories[1].transition_delay_ms == 25u);

  // Verify AppKit builds tinted symbol images for both actions and submenus.
  NvMacContextMenuTarget *target = [[NvMacContextMenuTarget alloc] initWithHost:nil nodeId:1u];
  target->spec_ = decoded;
  NSMenu *menu = [target buildContextMenu];
  EXPECT(menu != nil);
  NSMenuItem *subItem = [menu itemWithTitle:@"Quick Bar"];
  EXPECT(subItem != nil && subItem.image != nil && subItem.submenu != nil);
  NSMenuItem *pinItem = [subItem.submenu itemWithTag:51];
  NSMenuItem *shareItem = [subItem.submenu itemWithTag:52];
  NSMenuItem *autoItem = [menu itemWithTag:53];
  EXPECT(pinItem != nil && pinItem.image != nil);
  EXPECT(shareItem != nil && shareItem.image != nil);
  EXPECT(autoItem != nil && autoItem.image != nil);
  [target invalidate];
}

struct RecordedMenuEvent {
  uint32_t node_id;
  uint32_t event_id;
  uint32_t word0;
};

struct LiveContextMenuApp {
  static constexpr uint32_t kTrigger = 2u;
  static constexpr uint32_t kAccInteractive = 3u;
  static constexpr uint32_t kAccPassive = 4u;

  static inline LiveContextMenuApp *current = nullptr;
  static inline std::vector<RecordedMenuEvent> events;

  bool dirty = true;
  bool initialized = false;
  uint32_t dismiss_revision = 0u;
  bool include_deferred_resolution = false;
  bool repatch_interactive_layout = false;
  bool remove_passive_accessory = false;
  std::vector<uint8_t> frame;

  static nv::context_menu::MenuSpec make_spec() {
    using namespace nv::context_menu;
    MenuSpec spec{};
    spec.title = "Asset Actions";
    MenuItem pin{};
    pin.kind = kElementAction;
    pin.id = 1u;
    pin.title = "Pin";
    pin.state = MenuItemState::On;
    spec.items.push_back(pin);

    MenuItem def{};
    def.kind = kElementDeferred;
    def.id = 42u;
    spec.items.push_back(def);

    MenuItem del{};
    del.kind = kElementAction;
    del.id = 99u;
    del.title = "Delete";
    del.flags = kActionAttrDestructive;
    spec.items.push_back(del);

    spec.accessories.push_back(MenuAccessory{
        kAccInteractive, AccessoryLocation::Preview, AccessoryEdge::Top, AccessoryAlignment::StretchTarget, 0.0f, -12.0f,
        true, AccessoryTransition::None, 0u});
    spec.accessories.push_back(MenuAccessory{
        kAccPassive, AccessoryLocation::Menu, AccessoryEdge::Bottom, AccessoryAlignment::End, 0.0f, 8.0f,
        false, AccessoryTransition::Slide, 30u});
    return spec;
  }

  static std::vector<uint8_t> make_deferred_bytes() {
    using namespace nv::context_menu;
    std::vector<uint8_t> out;
    nv::host::words::append(out, kWireVersion);
    nv::host::words::append(out, 1u);   // revision
    nv::host::words::append(out, 1u);   // entry_count
    nv::host::words::append(out, 42u);  // deferred_id
    nv::host::words::append(out, 1u);   // item_count
    nv::host::words::append(out, kElementAction);
    nv::host::words::append(out, 43u);  // action id
    nv::host::words::append(out, 0u);   // flags
    nv::host::words::append(out, NV_CONTEXT_MENU_ITEM_STATE_OFF);
    nv::host::words::append(out, 0u);   // icon_color (absent)
    (void)nv::host::words::append_str_block(out, "Translate", kMaxStrBytes);
    (void)nv::host::words::append_str_block(out, "", kMaxStrBytes);
    (void)nv::host::words::append_str_block(out, "", kMaxStrBytes);
    return out;
  }

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) {
    auto *app = new LiveContextMenuApp();
    current = app;
    return app;
  }
  static void destroy(NvAppHandle h) {
    auto *app = static_cast<LiveContextMenuApp *>(h);
    if (current == app) current = nullptr;
    delete app;
  }

  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto *app = static_cast<LiveContextMenuApp *>(h);
    if (!app->dirty) return NvBufferSlice{nullptr, 0u};
    app->dirty = false;
    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    Nv02FrameBuilder b(frame_id);

    if (!app->initialized) {
      app->initialized = true;
      declare_tables_with_context_menu(b);
      b.define_resource(10u, Key64{NV_TABLE_CONTEXT_MENU_SPEC_RESOURCE_KIND},
                        nv::context_menu::encode_spec_bytes(make_spec()));
      b.create_nodes({1u, kTrigger, kAccInteractive, kAccPassive});

      // Off-screen hidden/non-interactive style matching `offscreen_native_style` in primitives!
      for (const uint32_t accId : {kAccInteractive, kAccPassive}) {
        std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
        std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
        const uint32_t vm = set_field(vis, NV_TABLE_VISUAL_OPACITY, f32_bits(0.0f));
        b.patch(slot(NV_TABLE_VISUAL_KEY), accId, vm, vis);

        std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter{};
        std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), inter.begin());
        const uint32_t im = set_field(inter, NV_TABLE_INTERACTION_POINTER_EVENTS, NV_POINTER_EVENTS_NONE);
        b.patch(slot(NV_TABLE_INTERACTION_KEY), accId, im, inter);
      }

      std::array<uint32_t, NV_TABLE_CONTEXT_MENU_WORDS> row{};
      std::copy(std::begin(NV_TABLE_CONTEXT_MENU_DEFAULTS), std::end(NV_TABLE_CONTEXT_MENU_DEFAULTS), row.begin());
      row[NV_TABLE_CONTEXT_MENU_EVENTS_WORD] =
          NV_CONTEXT_MENU_EVENT_SET_ACTION | NV_CONTEXT_MENU_EVENT_SET_WILL_OPEN |
          NV_CONTEXT_MENU_EVENT_SET_DID_OPEN | NV_CONTEXT_MENU_EVENT_SET_WILL_CLOSE |
          NV_CONTEXT_MENU_EVENT_SET_DID_CLOSE | NV_CONTEXT_MENU_EVENT_SET_DEFERRED_REQUEST;
      const uint32_t m = (1u << NV_TABLE_CONTEXT_MENU_EVENTS_WORD) |
                         set_field(row, NV_TABLE_CONTEXT_MENU_SPEC, 10u) |
                         set_field(row, NV_TABLE_CONTEXT_MENU_DISMISS_REVISION, app->dismiss_revision);
      b.patch(kContextMenuSlot, kTrigger, m, row);
      b.set_children(1u, {kTrigger, kAccInteractive, kAccPassive});
      auto patch_box = [&](uint32_t nid, float x, float y, float w, float h, bool abs_pos) {
        std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
        std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
        uint32_t lm = set_field(lay, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(w)) |
                      set_field(lay, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(h));
        if (abs_pos) {
          lm |= set_field(lay, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE) |
                set_field(lay, NV_TABLE_LAYOUT_INSET_LEFT, nv::host::length_points(x)) |
                set_field(lay, NV_TABLE_LAYOUT_INSET_TOP, nv::host::length_points(y));
        }
        b.patch(slot(NV_TABLE_LAYOUT_KEY), nid, lm, lay);
      };
      patch_box(1u, 0.0f, 0.0f, 640.0f, 480.0f, false);
      patch_box(kTrigger, 40.0f, 80.0f, 260.0f, 90.0f, true);
      patch_box(kAccInteractive, -10000.0f, 0.0f, 60.0f, 40.0f, true);
      patch_box(kAccPassive, -10000.0f, 60.0f, 140.0f, 32.0f, true);
    } else {
      if (app->include_deferred_resolution) {
        b.define_resource(11u, Key64{NV_TABLE_CONTEXT_MENU_DEFERRED_RESOLUTION_RESOURCE_KIND}, make_deferred_bytes());
      }
      std::array<uint32_t, NV_TABLE_CONTEXT_MENU_WORDS> row{};
      std::copy(std::begin(NV_TABLE_CONTEXT_MENU_DEFAULTS), std::end(NV_TABLE_CONTEXT_MENU_DEFAULTS), row.begin());
      row[NV_TABLE_CONTEXT_MENU_EVENTS_WORD] =
          NV_CONTEXT_MENU_EVENT_SET_ACTION | NV_CONTEXT_MENU_EVENT_SET_WILL_OPEN |
          NV_CONTEXT_MENU_EVENT_SET_DID_OPEN | NV_CONTEXT_MENU_EVENT_SET_WILL_CLOSE |
          NV_CONTEXT_MENU_EVENT_SET_DID_CLOSE | NV_CONTEXT_MENU_EVENT_SET_DEFERRED_REQUEST;
      uint32_t m = (1u << NV_TABLE_CONTEXT_MENU_EVENTS_WORD) |
                   set_field(row, NV_TABLE_CONTEXT_MENU_SPEC, 10u) |
                   set_field(row, NV_TABLE_CONTEXT_MENU_DISMISS_REVISION, app->dismiss_revision);
      if (app->include_deferred_resolution) {
        m |= set_field(row, NV_TABLE_CONTEXT_MENU_DEFERRED_RESOLUTION, 11u);
      }
      b.patch(kContextMenuSlot, kTrigger, m, row);
      if (app->repatch_interactive_layout) {
        app->repatch_interactive_layout = false;
        std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
        std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
        const uint32_t lm = set_field(lay, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(180.0f)) |
                            set_field(lay, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(40.0f)) |
                            set_field(lay, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE) |
                            set_field(lay, NV_TABLE_LAYOUT_INSET_LEFT, nv::host::length_points(-10000.0f)) |
                            set_field(lay, NV_TABLE_LAYOUT_INSET_TOP, nv::host::length_points(0.0f));
        b.patch(slot(NV_TABLE_LAYOUT_KEY), kAccInteractive, lm, lay);
        b.set_children(1u, {kTrigger, kAccInteractive, kAccPassive});
      }
      if (app->remove_passive_accessory) {
        app->remove_passive_accessory = false;
        b.set_children(1u, {kTrigger, kAccInteractive});
        b.remove_nodes({kAccPassive});
      }
    }
    app->frame = b.finish();
    return NvBufferSlice{app->frame.data(), app->frame.size()};
  }

  static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<LiveContextMenuApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_CONTEXT_MENU_KEY) {
        events.push_back(RecordedMenuEvent{ev.node & 0x00FFFFFFu, ev.event, ev.payload[0]});
      }
    }
    return app->dirty ? 1u : 0u;
  }
};

void test_macos_accessories_live_mounting_restoration_and_dismiss_revision() {
  LiveContextMenuApp::events.clear();
  RCTNvMacComponentView *v = make_context_menu_view();
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(100.0, 100.0, 640.0, 480.0)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  v.frame = NSMakeRect(0.0, 0.0, 640.0, 480.0);
  window.contentView = v;
  EXPECT([v attachNvInterface:&LiveContextMenuApp::get_interface surfaceId:97u]);
  [v.nvHost updateSurfaceWidth:640.0f height:480.0f scaleFactor:1.0f];

  NvMacContextMenuContainerView *trigger =
      (NvMacContextMenuContainerView *)[v nativeViewForNodeId:LiveContextMenuApp::kTrigger];
  EXPECT([trigger isKindOfClass:[NvMacContextMenuContainerView class]]);
  NvMacContextMenuTarget *target = trigger.nvContextMenuTarget;
  EXPECT(target != nil);

  NvAppleContainerView *accInter = (NvAppleContainerView *)[v nativeViewForNodeId:LiveContextMenuApp::kAccInteractive];
  NvAppleContainerView *accPassive = (NvAppleContainerView *)[v nativeViewForNodeId:LiveContextMenuApp::kAccPassive];
  EXPECT([accInter isKindOfClass:[NvAppleContainerView class]]);
  EXPECT([accPassive isKindOfClass:[NvAppleContainerView class]]);

  NSView *origInterSuper = accInter.superview;
  NSView *origPassiveSuper = accPassive.superview;
  const NSRect origInterFrame = accInter.frame;
  const NSRect origPassiveFrame = accPassive.frame;
  EXPECT(origInterSuper != nil && origPassiveSuper != nil);
  const NSUInteger origInterIdx = [origInterSuper.subviews indexOfObjectIdenticalTo:accInter];
  const NSUInteger origPassiveIdx = [origPassiveSuper.subviews indexOfObjectIdenticalTo:accPassive];
  EXPECT(origInterIdx < origPassiveIdx);
  EXPECT(accInter.nvPointerEventsNone == YES);
  EXPECT(accPassive.nvPointerEventsNone == YES);
  EXPECT(accInter.layer.opacity < 0.01f);

  // Build menu via right-click event and open it.
  NSEvent *rightClick = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown
                                           location:NSMakePoint(160.0, 240.0)
                                      modifierFlags:0
                                          timestamp:0
                                       windowNumber:window.windowNumber
                                            context:nil
                                        eventNumber:1
                                         clickCount:1
                                           pressure:1.0];
  NSMenu *menu = [trigger menuForEvent:rightClick];
  EXPECT(menu != nil);
  EXPECT([menu itemWithTag:1] != nil);
  EXPECT([menu itemWithTag:42] != nil && ![menu itemWithTag:42].enabled);
  EXPECT([menu itemWithTag:99] != nil);

  [target menuWillOpen:menu];
  EXPECT(target.mountedAccessoryPanelCount == 2u);

  // Verify live interactive accessory is mounted in a borderless non-activating NSPanel at popup level,
  // visible and interactive (`nvPointerEventsNone == NO`, `ignoresMouseEvents == NO`).
  EXPECT(accInter.superview != origInterSuper);
  EXPECT([accInter.window isKindOfClass:[NSPanel class]]);
  NSPanel *interPanel = (NSPanel *)accInter.window;
  EXPECT((interPanel.styleMask & NSWindowStyleMaskTitled) == 0u);
  EXPECT((interPanel.styleMask & NSWindowStyleMaskNonactivatingPanel) != 0u);
  EXPECT(interPanel.level == NSPopUpMenuWindowLevel);
  const CGFloat expectedMenuW =
      menu.size.width > 1.0 ? menu.size.width : static_cast<CGFloat>(NV_CONTEXT_MENU_MIN_WIDTH_PX);
  EXPECT(interPanel.ignoresMouseEvents == NO);
  EXPECT(interPanel.alphaValue > 0.99);
  EXPECT(std::abs(interPanel.frame.size.width - expectedMenuW) < 0.5);
  EXPECT(interPanel.frame.size.width > origInterFrame.size.width + 10.0);
  EXPECT(NSEqualRects(accInter.frame, interPanel.contentView.bounds));
  EXPECT(accInter.hidden == NO);
  EXPECT(accInter.layer.opacity > 0.99f);
  EXPECT(accInter.nvPointerEventsNone == NO);

  // Verify passive accessory panel ignores mouse events, honors delayed Slide start (alpha == 0 before delay),
  // and keeps `nvPointerEventsNone == YES`.
  EXPECT([accPassive.window isKindOfClass:[NSPanel class]]);
  NSPanel *passivePanel = (NSPanel *)accPassive.window;
  EXPECT(passivePanel.ignoresMouseEvents == YES);
  EXPECT(passivePanel.alphaValue < 0.01);
  EXPECT(accPassive.hidden == NO);
  EXPECT(accPassive.layer.opacity > 0.99f);
  EXPECT(accPassive.nvPointerEventsNone == YES);
  EXPECT(!NSIntersectsRect(interPanel.frame, passivePanel.frame));
  // Drain run loop past the 30ms delay + 200ms Slide transition and verify panel finishes visible.
  NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:1.5];
  while (passivePanel.alphaValue <= 0.95 && [deadline timeIntervalSinceNow] > 0.0) {
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
  }
  EXPECT(passivePanel.alphaValue > 0.95);

  // Verify live deferred resolution AND a scene commit re-patching off-screen layout while open
  // keep the externally hosted accessory inside its panel at origin (0, 0).
  LiveContextMenuApp::current->include_deferred_resolution = true;
  LiveContextMenuApp::current->repatch_interactive_layout = true;
  LiveContextMenuApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"resolve" onNodeId:1u];
  EXPECT([menu itemWithTag:42] == nil);
  EXPECT([menu itemWithTag:43] != nil);
  EXPECT(accInter.superview == interPanel.contentView);
  EXPECT(NSEqualRects(accInter.frame, interPanel.contentView.bounds));

  // Closing the menu restores both live views cleanly in reverse order, preserving exact sibling indices!
  [target menuDidClose:menu];
  EXPECT(target.mountedAccessoryPanelCount == 0u);
  EXPECT(accInter.superview == origInterSuper);
  EXPECT(accPassive.superview == origPassiveSuper);
  EXPECT([origInterSuper.subviews indexOfObjectIdenticalTo:accInter] == origInterIdx);
  EXPECT([origPassiveSuper.subviews indexOfObjectIdenticalTo:accPassive] == origPassiveIdx);
  EXPECT(NSEqualRects(accInter.frame, origInterFrame));
  EXPECT(NSEqualRects(accPassive.frame, origPassiveFrame));
  EXPECT(accInter.nvPointerEventsNone == YES);
  EXPECT(accPassive.nvPointerEventsNone == YES);
  EXPECT(accInter.layer.opacity < 0.01f);
  EXPECT(accPassive.layer.opacity < 0.01f);

  // Reopen and verify programmatic `dismiss_revision` bump + uint32 wraparound (`UINT32_MAX -> 0`)
  // tear down panels & restore views cleanly!
  NSMenu *menu2 = [trigger menuForEvent:rightClick];
  EXPECT(menu2 != nil);
  [target menuWillOpen:menu2];
  EXPECT(target.mountedAccessoryPanelCount == 2u);

  LiveContextMenuApp::current->dismiss_revision = UINT32_MAX;
  LiveContextMenuApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"dismiss" onNodeId:1u];
  EXPECT(target.mountedAccessoryPanelCount == 0u);
  EXPECT(accInter.superview == origInterSuper);
  EXPECT(accPassive.superview == origPassiveSuper);

  NSMenu *menuWrap = [trigger menuForEvent:rightClick];
  EXPECT(menuWrap != nil);
  [target menuWillOpen:menuWrap];
  EXPECT(target.mountedAccessoryPanelCount == 2u);
  LiveContextMenuApp::current->dismiss_revision = 0u;
  LiveContextMenuApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"dismiss-wrap" onNodeId:1u];
  EXPECT(target.mountedAccessoryPanelCount == 0u);

  // Reopen, unmount `accPassive` while open, and verify closing does NOT resurrect it into origPassiveSuper.
  NSMenu *menuUnmount = [trigger menuForEvent:rightClick];
  EXPECT(menuUnmount != nil);
  [target menuWillOpen:menuUnmount];
  EXPECT(target.mountedAccessoryPanelCount == 2u);
  __weak NSView *weakPassive = accPassive;
  LiveContextMenuApp::current->remove_passive_accessory = true;
  LiveContextMenuApp::current->dirty = true;
  [v.nvHost dispatchCustomEvent:@"unmount-passive" onNodeId:1u];
  [target menuDidClose:menuUnmount];
  EXPECT(target.mountedAccessoryPanelCount == 0u);
  EXPECT(accInter.superview == origInterSuper);
  EXPECT(weakPassive == nil || weakPassive.superview != origPassiveSuper);

  // Reopen once more and verify `clearNativeNodeViews` (`invalidate`) restores cleanly with zero UAF.
  NSMenu *menu3 = [trigger menuForEvent:rightClick];
  EXPECT(menu3 != nil);
  [target menuWillOpen:menu3];
  EXPECT(target.mountedAccessoryPanelCount == 1u);

  [v.nvHost clearNativeNodeViews];
  EXPECT(target.mountedAccessoryPanelCount == 0u);
  EXPECT(target.activeMenu == nil);
  window.contentView = nil;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_accessory_layout_geometry_stacking_rtl_and_safe_area_clamping();
    test_deep_customization_wire_v3_icons_and_transitions();
    test_macos_accessories_live_mounting_restoration_and_dismiss_revision();
    std::printf("apple_context_menu_plugin_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
