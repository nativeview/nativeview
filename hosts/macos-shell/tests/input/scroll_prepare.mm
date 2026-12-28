// Apple Slice 3 scroll-prepare & same-CATransaction inline drain suite:
// 1. AppKit `NvMacScrollDocumentView` `prepareContentInRect:` preserves responsive scrolling,
//    dispatches `NV_SCROLL_EVENT_PREPARE` synchronously when subscribed, deduplicates within 0.5pt,
//    resets dedup on content resize, skips unsubscribed/invalid rects, and never mutates `scroll_offset`.
// 2. Mid-reconcile `dispatchScrollOnNodeId:` & `dispatchScrollPrepareOnNodeId:` coalesce per
//    `(kind, nodeId)` and drain synchronously inside the same `renderFrame` / `CATransaction`
//    (zero async runloop turn needed) with a strict 2-iteration cap + deferred fallback.
// 3. UIKit `scrollViewWillEndDragging:` bounded lookahead helper (`nv::apple::fling_prepare_rect`)
//    caps lookahead at 2 viewport extents, clamps to content bounds, respects `nvScrollAxes`,
//    skips non-extending/invalid inputs, and never mutates `targetContentOffset`.
#include <nv/macos_shell/testing/harness.hpp>
#import <nv/apple/scroll_sync.h>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <limits>
#include <vector>

namespace {

constexpr uint32_t kPrepScroll = 2u;
constexpr uint32_t kPrepChild = 3u;
constexpr uint32_t kUnsubScroll = 4u;
constexpr uint32_t kUnsubChild = 5u;
constexpr uint32_t kPreparedItem = 6u;
constexpr uint32_t kDisabledScroll = 7u;
constexpr uint32_t kDisabledChild = 8u;
constexpr uint32_t kDisabledAncestor = 9u;
constexpr uint32_t kAncestorDisabledScroll = 10u;
constexpr uint32_t kAncestorDisabledChild = 11u;
constexpr uint32_t kModalOverlay = 12u;
constexpr uint32_t kModalFocusBox = 13u;

struct RecordedScroll {
  uint32_t event;
  uint32_t node;
  float x;
  float y;
  float w;
  float h;
};

struct ScrollPrepareTestApp {
  static inline std::vector<RecordedScroll> g_events;
  static inline bool g_mount_prepared_item_on_prepare = false;
  static inline bool g_dirty_scroll_on_prepare = false;
  static inline bool g_open_modal_in_initial_frame = false;
  static inline bool g_emit_on_events = false;
  static inline bool g_saw_modal_focus = false;
  static inline uint32_t g_drain_emitted_calls = 0u;
  static inline uint32_t g_render_seq = 0u;

  std::vector<uint8_t> frame_;
  nv::host::OwnedEvents emitted_;
  nv::host::OwnedEvents drained_;
  uint64_t frame_seq_ = 0u;
  bool built_ = false;
  bool dirty_ = false;
  bool prepared_item_mounted_ = false;
  uint32_t bg_toggle_ = 0u;

  static uint32_t set_props(NvAppHandle, const NvMapEntry *, uint32_t) { return 0u; }
  static NvEventBatch drain_emitted(NvAppHandle h) {
    auto *app = static_cast<ScrollPrepareTestApp *>(h);
    ++g_drain_emitted_calls;
    app->drained_.swap(app->emitted_);
    app->emitted_.clear();
    return app->drained_.batch();
  }

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    static const NvComponentApi kComponent{&set_props, &drain_emitted};
    if (id == NV_IFACE_SURFACE) return &kSurface;
    if (id == NV_IFACE_COMPONENT) return &kComponent;
    return nullptr;
  }

  static NvAppHandle create(uint32_t) { return new ScrollPrepareTestApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<ScrollPrepareTestApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t) {
    auto *app = static_cast<ScrollPrepareTestApp *>(h);
    if (app->built_ && !app->dirty_) return NvBufferSlice{nullptr, 0u};
    const bool initial = !app->built_;
    app->built_ = true;
    app->dirty_ = false;
    ++g_render_seq;

    auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
    auto defaults = []<size_t N>(const uint32_t (&d)[N]) {
      std::array<uint32_t, N> a{};
      std::copy(std::begin(d), std::end(d), a.begin());
      return a;
    };
    auto fbits = [](float v) { return std::bit_cast<uint32_t>(v); };

    Nv02FrameBuilder b(++app->frame_seq_);
    if (initial) {
      b.declare_core_tables().create_nodes({1u, kPrepScroll, kPrepChild, kUnsubScroll, kUnsubChild,
                                            kDisabledScroll, kDisabledChild, kDisabledAncestor,
                                            kAncestorDisabledScroll, kAncestorDisabledChild});
      if (g_open_modal_in_initial_frame) b.create_nodes({kModalOverlay, kModalFocusBox});
      auto root_lay = defaults(NV_TABLE_LAYOUT_DEFAULTS);
      b.patch(slot(NV_TABLE_LAYOUT_KEY), 1u,
              set_field(root_lay, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN), root_lay);

      auto add_scroller = [&](uint32_t sc_id, uint32_t child_id, uint32_t ev_mask, bool disabled) {
        auto sl = defaults(NV_TABLE_LAYOUT_DEFAULTS);
        b.patch(slot(NV_TABLE_LAYOUT_KEY), sc_id,
                set_field(sl, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
                    set_field(sl, NV_TABLE_LAYOUT_HEIGHT, fbits(200.0f)),
                sl);
        auto sc = defaults(NV_TABLE_SCROLL_DEFAULTS);
        uint32_t sc_mask = set_field(sc, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
        sc[NV_TABLE_SCROLL_EVENTS_WORD] = ev_mask;
        sc_mask |= 1u << NV_TABLE_SCROLL_EVENTS_WORD;
        b.patch(slot(NV_TABLE_SCROLL_KEY), sc_id, sc_mask, sc);
        if (disabled) {
          auto inter = defaults(NV_TABLE_INTERACTION_DEFAULTS);
          b.patch(slot(NV_TABLE_INTERACTION_KEY), sc_id, set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
        }

        auto cl = defaults(NV_TABLE_LAYOUT_DEFAULTS);
        b.patch(slot(NV_TABLE_LAYOUT_KEY), child_id,
                set_field(cl, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
                    set_field(cl, NV_TABLE_LAYOUT_HEIGHT, fbits(2000.0f)) |
                    set_field(cl, NV_TABLE_LAYOUT_FLEX_SHRINK, fbits(0.0f)),
                cl);
        b.set_children(sc_id, {child_id});
      };

      const uint32_t kPrepMask = NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_PREPARE;
      add_scroller(kPrepScroll, kPrepChild, kPrepMask, false);
      add_scroller(kUnsubScroll, kUnsubChild, NV_SCROLL_EVENT_SET_SCROLL, false);
      add_scroller(kDisabledScroll, kDisabledChild, kPrepMask, true);
      add_scroller(kAncestorDisabledScroll, kAncestorDisabledChild, kPrepMask, false);
      {
        auto ai = defaults(NV_TABLE_INTERACTION_DEFAULTS);
        b.patch(slot(NV_TABLE_INTERACTION_KEY), kDisabledAncestor,
                set_field(ai, NV_TABLE_INTERACTION_DISABLED, 1u), ai);
        b.set_children(kDisabledAncestor, {kAncestorDisabledScroll});
      }
      if (g_open_modal_in_initial_frame) {
        auto ov = defaults(NV_TABLE_OVERLAY_DEFAULTS);
        b.patch(slot(NV_TABLE_OVERLAY_KEY), kModalOverlay,
                set_field(ov, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN | NV_OVERLAY_FLAGS_BACKDROP_SCRIM) |
                    set_field(ov, NV_TABLE_OVERLAY_LAYER, static_cast<uint32_t>(NV_OVERLAY_LAYER_MODAL)),
                ov);
        auto ml = defaults(NV_TABLE_LAYOUT_DEFAULTS);
        b.patch(slot(NV_TABLE_LAYOUT_KEY), kModalFocusBox,
                set_field(ml, NV_TABLE_LAYOUT_WIDTH, fbits(120.0f)) |
                    set_field(ml, NV_TABLE_LAYOUT_HEIGHT, fbits(40.0f)),
                ml);
        auto mi = defaults(NV_TABLE_INTERACTION_DEFAULTS);
        b.patch(slot(NV_TABLE_INTERACTION_KEY), kModalFocusBox,
                set_field(mi, NV_TABLE_INTERACTION_FOCUSABLE, 1u), mi);
        b.set_children(kModalOverlay, {kModalFocusBox});
        b.set_children(1u, {kPrepScroll, kUnsubScroll, kDisabledScroll, kDisabledAncestor, kModalOverlay});
      } else {
        b.set_children(1u, {kPrepScroll, kUnsubScroll, kDisabledScroll, kDisabledAncestor});
      }
    } else {
      if (g_mount_prepared_item_on_prepare && !app->prepared_item_mounted_) {
        app->prepared_item_mounted_ = true;
        b.create_nodes({kPreparedItem});
        auto il = defaults(NV_TABLE_LAYOUT_DEFAULTS);
        b.patch(slot(NV_TABLE_LAYOUT_KEY), kPreparedItem,
                set_field(il, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
                    set_field(il, NV_TABLE_LAYOUT_HEIGHT, fbits(100.0f)) |
                    set_field(il, NV_TABLE_LAYOUT_FLEX_SHRINK, fbits(0.0f)),
                il);
        b.set_children(kPrepScroll, {kPrepChild, kPreparedItem});
      }
      if (g_dirty_scroll_on_prepare) {
        app->bg_toggle_ ^= 1u;
        auto vis = defaults(NV_TABLE_VISUAL_DEFAULTS);
        const uint32_t rgba = app->bg_toggle_ ? 0xFF102030u : 0xFF302010u;
        b.patch(slot(NV_TABLE_VISUAL_KEY), kPrepScroll, set_field(vis, NV_TABLE_VISUAL_BACKGROUND, rgba), vis);
      }
    }

    app->frame_ = b.finish();
    return NvBufferSlice{app->frame_.data(), app->frame_.size()};
  }

  static uint32_t dispatch_events(NvAppHandle h, NvEventBatch batch) {
    auto *app = static_cast<ScrollPrepareTestApp *>(h);
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table == NV_TABLE_INTERACTION_KEY && ev.event == NV_INTERACTION_EVENT_FOCUS &&
          (ev.node & 0x00FFFFFFu) == kModalFocusBox) {
        g_saw_modal_focus = true;
        if (g_emit_on_events) {
          (void)app->emitted_.push_custom(1u, kModalFocusBox, 0u, "focus", {}, NV_EVENT_FLAG_NO_BUBBLE);
        }
      } else if (ev.table == NV_TABLE_SCROLL_KEY) {
        g_events.push_back(RecordedScroll{
            ev.event,
            ev.node & 0x00FFFFFFu,
            nv::host::event_payload_f32(ev, 0u),
            nv::host::event_payload_f32(ev, 1u),
            nv::host::event_payload_f32(ev, 2u),
            nv::host::event_payload_f32(ev, 3u),
        });
        if (ev.event == NV_SCROLL_EVENT_PREPARE) {
          if (g_emit_on_events) {
            (void)app->emitted_.push_custom(1u, kPrepScroll, 0u, "prepare", {}, NV_EVENT_FLAG_NO_BUBBLE);
          }
          if (g_mount_prepared_item_on_prepare || g_dirty_scroll_on_prepare) {
            app->dirty_ = true;
          }
        }
      }
    }
    return app->dirty_ ? 1u : 0u;
  }
};

std::vector<RecordedScroll> events_of(uint32_t kind, uint32_t node) {
  std::vector<RecordedScroll> out;
  for (const RecordedScroll &e : ScrollPrepareTestApp::g_events) {
    if (e.event == kind && e.node == node) out.push_back(e);
  }
  return out;
}

void spin() {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
}

}  // namespace

@interface NvScrollPrepareHookView : RCTNvMacComponentView
@property (nonatomic, copy, nullable) void (^onUpdateNode)(uint32_t nodeId);
@property (nonatomic, copy, nullable) void (^onDestroyNode)(uint32_t nodeId);
@end

@implementation NvScrollPrepareHookView
- (void)nvUpdateNativeView:(NSView *)view forNode:(const nv::apple::NodeView &)node {
  [super nvUpdateNativeView:view forNode:node];
  if (self.onUpdateNode != nil) self.onUpdateNode(node.node_id);
}
- (void)nvWillDestroyNativeView:(NSView *)view forNodeId:(uint32_t)nodeId {
  [super nvWillDestroyNativeView:view forNodeId:nodeId];
  if (self.onDestroyNode != nil) self.onDestroyNode(nodeId);
}
@end

static void reset_test_app_flags() {
  ScrollPrepareTestApp::g_events.clear();
  ScrollPrepareTestApp::g_mount_prepared_item_on_prepare = false;
  ScrollPrepareTestApp::g_dirty_scroll_on_prepare = false;
  ScrollPrepareTestApp::g_open_modal_in_initial_frame = false;
  ScrollPrepareTestApp::g_emit_on_events = false;
  ScrollPrepareTestApp::g_saw_modal_focus = false;
  ScrollPrepareTestApp::g_drain_emitted_calls = 0u;
}

static void test_appkit_prepare_content_in_rect() {
  reset_test_app_flags();

  RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 500)];
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 500)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.contentView = view;
  [view layoutSubtreeIfNeeded];
  CHECK([view.nvHost attachInterface:&ScrollPrepareTestApp::get_interface surfaceId:1u]);
  [view.nvHost updateSurfaceWidth:400.0f height:500.0f scaleFactor:1.0f];
  spin();

  NSScrollView *svPrep = (NSScrollView *)[view nativeViewForNodeId:kPrepScroll];
  NSScrollView *svUnsub = (NSScrollView *)[view nativeViewForNodeId:kUnsubScroll];
  CHECK([svPrep isKindOfClass:[NSScrollView class]]);
  CHECK([svUnsub isKindOfClass:[NSScrollView class]]);
  CHECK(svPrep.documentView != nil);

  // Responsive scrolling must remain enabled on both scroll view and document view.
  CHECK([[svPrep class] isCompatibleWithResponsiveScrolling]);
  CHECK([[svPrep.documentView class] isCompatibleWithResponsiveScrolling]);

  // Seed runtime scroll_offset at (0, 120) so we can prove Prepare never mutates it.
  [view.nvHost dispatchScrollOnNodeId:kPrepScroll x:0.0f y:120.0f contentWidth:300.0f contentHeight:2000.0f];
  spin();
  auto read_scroll_y = [&]() -> float {
    __block float out = -1.0f;
    [view.nvHost withSceneReader:^(const nv::host::SceneReader &sr) {
      out = sr.scroll_offset(kPrepScroll).y;
    }];
    return out;
  };
  CHECK(std::abs(read_scroll_y() - 120.0f) <= 0.5f);

  // 1. Subscribed prepareContentInRect: dispatches synchronously with exact rect and leaves scroll_offset untouched.
  ScrollPrepareTestApp::g_events.clear();
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, 200.0, 300.0, 600.0)];
  {
    const auto preps = events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll);
    CHECK(preps.size() == 1u);
    if (preps.size() == 1u) {
      CHECK(std::abs(preps[0].x - 0.0f) <= 0.01f);
      CHECK(std::abs(preps[0].y - 200.0f) <= 0.01f);
      CHECK(std::abs(preps[0].w - 300.0f) <= 0.01f);
      CHECK(std::abs(preps[0].h - 600.0f) <= 0.01f);
    }
    CHECK(std::abs(read_scroll_y() - 120.0f) <= 0.5f);
  }

  // 2. Identical rect within 0.5pt epsilon is deduplicated (zero new events).
  ScrollPrepareTestApp::g_events.clear();
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.2, 200.3, 300.1, 599.8)];
  CHECK(events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll).empty());

  // 3. Distinct rect (> 0.5pt delta) dispatches immediately.
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, 400.0, 300.0, 600.0)];
  {
    const auto preps = events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll);
    CHECK(preps.size() == 1u);
    if (preps.size() == 1u) {
      CHECK(std::abs(preps[0].y - 400.0f) <= 0.01f);
    }
  }

  // 4. Scroll content resize resets dedup cache so the same rect dispatches again.
  ScrollPrepareTestApp::g_events.clear();
  [view nvUpdateScrollView:svPrep contentSize:CGSizeMake(300.0, 2400.0)];
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, 400.0, 300.0, 600.0)];
  CHECK(events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll).size() == 1u);

  // 5. Invalid / non-positive / non-finite rects are ignored.
  ScrollPrepareTestApp::g_events.clear();
  const float nan_v = std::numeric_limits<float>::quiet_NaN();
  const float inf_v = std::numeric_limits<float>::infinity();
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, 0.0, 0.0, 600.0)];
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, 0.0, 300.0, -10.0)];
  [view.nvHost dispatchScrollPrepareOnNodeId:kPrepScroll x:nan_v y:0.0f width:300.0f height:600.0f];
  [view.nvHost dispatchScrollPrepareOnNodeId:kPrepScroll x:0.0f y:inf_v width:300.0f height:600.0f];
  [view.nvHost dispatchScrollPrepareOnNodeId:kPrepScroll x:0.0f y:0.0f width:-1.0f height:600.0f];
  CHECK(events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll).empty());

  // 6. Unsubscribed scroll container skips prepareContentInRect: and direct dispatch.
  ScrollPrepareTestApp::g_events.clear();
  [svUnsub.documentView prepareContentInRect:NSMakeRect(0.0, 200.0, 300.0, 600.0)];
  [view.nvHost dispatchScrollPrepareOnNodeId:kUnsubScroll x:0.0f y:200.0f width:300.0f height:600.0f];
  CHECK(events_of(NV_SCROLL_EVENT_PREPARE, kUnsubScroll).empty());

  // 7. Rubber-band negative & overdraw rects clamp to document bounds and deduplicate across bounces.
  ScrollPrepareTestApp::g_events.clear();
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, -120.0, 300.0, 720.0)];
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, -80.0, 300.0, 680.0)];  // same clamped (0,0,300,600)
  {
    const auto preps = events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll);
    CHECK(preps.size() == 1u);
    if (preps.size() == 1u) {
      CHECK(std::abs(preps[0].x - 0.0f) <= 0.01f && std::abs(preps[0].y - 0.0f) <= 0.01f);
      CHECK(std::abs(preps[0].w - 300.0f) <= 0.01f && std::abs(preps[0].h - 600.0f) <= 0.01f);
    }
  }
  ScrollPrepareTestApp::g_events.clear();
  [svPrep.documentView prepareContentInRect:NSMakeRect(-50.0, 100.0, 400.0, 300.0)];  // left/right overdraw
  {
    const auto preps = events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll);
    CHECK(preps.size() == 1u);
    if (preps.size() == 1u) {
      CHECK(std::abs(preps[0].x - 0.0f) <= 0.01f && std::abs(preps[0].y - 100.0f) <= 0.01f);
      CHECK(std::abs(preps[0].w - 300.0f) <= 0.01f && std::abs(preps[0].h - 300.0f) <= 0.01f);
    }
  }
  ScrollPrepareTestApp::g_events.clear();
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, 2100.0, 300.0, 600.0)];  // doc height = 2400 -> h=300
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, 2100.0, 300.0, 650.0)];  // dedup across bounce
  [svPrep.documentView prepareContentInRect:NSMakeRect(0.0, -500.0, 300.0, 200.0)];  // fully outside -> ignored
  {
    const auto preps = events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll);
    CHECK(preps.size() == 1u);
    if (preps.size() == 1u) {
      CHECK(std::abs(preps[0].y - 2100.0f) <= 0.01f && std::abs(preps[0].h - 300.0f) <= 0.01f);
    }
  }

  // 8. Disabled scroll container and scroll container inside disabled ancestor emit zero Prepare events.
  NSScrollView *svDisabled = (NSScrollView *)[view nativeViewForNodeId:kDisabledScroll];
  NSScrollView *svAncDisabled = (NSScrollView *)[view nativeViewForNodeId:kAncestorDisabledScroll];
  CHECK([svDisabled isKindOfClass:[NSScrollView class]] && svDisabled.documentView != nil);
  CHECK([svAncDisabled isKindOfClass:[NSScrollView class]] && svAncDisabled.documentView != nil);
  ScrollPrepareTestApp::g_events.clear();
  [svDisabled.documentView prepareContentInRect:NSMakeRect(0.0, 100.0, 300.0, 500.0)];
  [view.nvHost dispatchScrollPrepareOnNodeId:kDisabledScroll x:0.0f y:100.0f width:300.0f height:500.0f];
  [svAncDisabled.documentView prepareContentInRect:NSMakeRect(0.0, 100.0, 300.0, 500.0)];
  [view.nvHost dispatchScrollPrepareOnNodeId:kAncestorDisabledScroll x:0.0f y:100.0f width:300.0f height:500.0f];
  CHECK(events_of(NV_SCROLL_EVENT_PREPARE, kDisabledScroll).empty());
  CHECK(events_of(NV_SCROLL_EVENT_PREPARE, kAncestorDisabledScroll).empty());

  [view.nvHost teardownSession];
}

static void test_mid_reconcile_same_transaction_drain() {
  reset_test_app_flags();
  ScrollPrepareTestApp::g_mount_prepared_item_on_prepare = true;

  NvScrollPrepareHookView *view = [[NvScrollPrepareHookView alloc] initWithFrame:NSMakeRect(0, 0, 400, 500)];
  __weak NvScrollPrepareHookView *weakView = view;
  __block bool injected = false;
  __block bool sawReconciling = false;
  view.onUpdateNode = ^(uint32_t nodeId) {
    NvScrollPrepareHookView *strong = weakView;
    if (strong == nil || injected || nodeId != kPrepScroll) return;
    sawReconciling = strong.nvHost.isReconciling == YES;
    injected = true;
    // Initial newly-subscribed `Scroll(0, 0)` snapshot may already have been emitted on Frame 1;
    // verify it (if present) and clear so assertions below strictly test mid-reconcile coalescing.
    const auto initialScrolls = events_of(NV_SCROLL_EVENT_SCROLL, kPrepScroll);
    CHECK(initialScrolls.size() <= 1u);
    if (!initialScrolls.empty()) CHECK(std::abs(initialScrolls[0].y) <= 0.5f);
    ScrollPrepareTestApp::g_events.clear();
    // Queue duplicate SCROLL and PREPARE events mid-reconcile: latest values must coalesce and drain inline.
    [strong.nvHost dispatchScrollOnNodeId:kPrepScroll x:0.0f y:50.0f contentWidth:300.0f contentHeight:2000.0f];
    [strong.nvHost dispatchScrollOnNodeId:kPrepScroll x:0.0f y:250.0f contentWidth:300.0f contentHeight:2000.0f];
    [strong.nvHost dispatchScrollPrepareOnNodeId:kPrepScroll x:0.0f y:300.0f width:300.0f height:400.0f];
    [strong.nvHost dispatchScrollPrepareOnNodeId:kPrepScroll x:0.0f y:350.0f width:300.0f height:600.0f];
  };

  // Attach & render synchronously — DO NOT spin NSRunLoop!
  CHECK([view.nvHost attachInterface:&ScrollPrepareTestApp::get_interface surfaceId:1u]);
  CHECK(injected);
  CHECK(sawReconciling);

  // Immediately after attachInterface/renderFrame returns (0 runloop spins):
  // 1. Coalesced SCROLL (y=250) and PREPARE (y=350, h=600) already dispatched.
  const auto scrolls = events_of(NV_SCROLL_EVENT_SCROLL, kPrepScroll);
  const auto preps = events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll);
  CHECK(scrolls.size() == 1u);
  if (scrolls.size() == 1u) CHECK(std::abs(scrolls[0].y - 250.0f) <= 0.5f);
  CHECK(preps.size() == 1u);
  if (preps.size() == 1u) {
    CHECK(std::abs(preps[0].y - 350.0f) <= 0.5f);
    CHECK(std::abs(preps[0].h - 600.0f) <= 0.5f);
  }
  // 2. App's newly mounted prepared child is already realized synchronously inside the same CATransaction!
  CHECK([view nativeViewForNodeId:kPreparedItem] != nil);

  view.onUpdateNode = nil;
  [view.nvHost teardownSession];
}

static void test_bounded_inline_reentrancy_termination() {
  reset_test_app_flags();
  ScrollPrepareTestApp::g_dirty_scroll_on_prepare = true;

  NvScrollPrepareHookView *view = [[NvScrollPrepareHookView alloc] initWithFrame:NSMakeRect(0, 0, 400, 500)];
  __weak NvScrollPrepareHookView *weakView = view;
  __block int injectCount = 0;
  view.onUpdateNode = ^(uint32_t nodeId) {
    NvScrollPrepareHookView *strong = weakView;
    if (strong == nil || nodeId != kPrepScroll || injectCount >= 4) return;
    ++injectCount;
    const float y = 1000.0f + static_cast<float>(injectCount - 1) * 100.0f;
    [strong.nvHost dispatchScrollPrepareOnNodeId:kPrepScroll x:0.0f y:y width:300.0f height:400.0f];
  };

  // Synchronous render: pass 0 queues y=1000 -> inline iter 1 dispatches 1000 & pass 1 queues 1100
  // -> inline iter 2 dispatches 1100 & pass 2 queues 1200 -> cap hit -> 1200 deferred to next turn.
  CHECK([view.nvHost attachInterface:&ScrollPrepareTestApp::get_interface surfaceId:1u]);
  CHECK(injectCount == 3);
  {
    const auto inlinePreps = events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll);
    CHECK(inlinePreps.size() == 2u);
    if (inlinePreps.size() == 2u) {
      CHECK(std::abs(inlinePreps[0].y - 1000.0f) <= 0.5f);
      CHECK(std::abs(inlinePreps[1].y - 1100.0f) <= 0.5f);
    }
  }

  // Spinning the runloop drains the overflowed deferred entry (1200) and its follow-up (1300) cleanly.
  spin();
  CHECK(injectCount == 4);
  {
    const auto allPreps = events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll);
    CHECK(allPreps.size() == 4u);
    if (allPreps.size() == 4u) {
      CHECK(std::abs(allPreps[2].y - 1200.0f) <= 0.5f);
      CHECK(std::abs(allPreps[3].y - 1300.0f) <= 0.5f);
    }
  }

  view.onUpdateNode = nil;
  [view.nvHost teardownSession];
}

static void test_reentrant_render_frame_depth_and_clear_pending() {
  reset_test_app_flags();
  ScrollPrepareTestApp::g_mount_prepared_item_on_prepare = true;
  ScrollPrepareTestApp::g_open_modal_in_initial_frame = true;
  ScrollPrepareTestApp::g_emit_on_events = true;

  NvScrollPrepareHookView *view = [[NvScrollPrepareHookView alloc] initWithFrame:NSMakeRect(0, 0, 400, 500)];
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 500)
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.contentView = view;
  __weak NvScrollPrepareHookView *weakView = view;
  __block bool injected = false;
  __block bool preparedItemMountedBeforeEmit = true;
  NSMutableArray<NSString *> *emitted = [NSMutableArray array];
  view.onUpdateNode = ^(uint32_t nodeId) {
    NvScrollPrepareHookView *strong = weakView;
    if (strong == nil || injected || nodeId != kPrepScroll) return;
    injected = true;
    [strong.nvHost dispatchScrollPrepareOnNodeId:kPrepScroll x:0.0f y:300.0f width:300.0f height:500.0f];
  };
  view.onNvEvent = ^(NSString *name, NSDictionary<NSString *, id> *) {
    NvScrollPrepareHookView *strong = weakView;
    [emitted addObject:name];
    if ([strong nativeViewForNodeId:kPreparedItem] == nil) preparedItemMountedBeforeEmit = false;
  };

  // Opening a modal triggers `_settleOverlayFocusFrom:` -> synchronous focus callback -> re-entrant
  // `renderFrame` BEFORE `_drainPendingScrollEvents`. `_renderFrameDepth` must remain > 0 across
  // the nested render so `drainEmittedEvents` runs once at outer frame exit after inline drain settles.
  CHECK([view.nvHost attachInterface:&ScrollPrepareTestApp::get_interface surfaceId:1u]);
  CHECK(injected);
  CHECK(ScrollPrepareTestApp::g_saw_modal_focus);
  CHECK([view nativeViewForNodeId:kPreparedItem] != nil);
  CHECK(ScrollPrepareTestApp::g_drain_emitted_calls == 1u);
  CHECK(preparedItemMountedBeforeEmit);
  CHECK(emitted.count == 2u && [emitted[0] isEqualToString:@"focus"] && [emitted[1] isEqualToString:@"prepare"]);

  // `clearNativeNodeViews` must clear any pending scroll events queued while tearing down views.
  view.onUpdateNode = nil;
  view.onNvEvent = nil;
  ScrollPrepareTestApp::g_events.clear();
  __block bool queuedDuringDestroy = false;
  view.onDestroyNode = ^(uint32_t nodeId) {
    NvScrollPrepareHookView *strong = weakView;
    if (strong != nil && nodeId == kPrepScroll) {
      queuedDuringDestroy = true;
      [strong.nvHost dispatchScrollPrepareOnNodeId:kPrepScroll x:0.0f y:700.0f width:300.0f height:400.0f];
    }
  };
  [view.nvHost clearNativeNodeViews];
  view.onDestroyNode = nil;
  CHECK(queuedDuringDestroy);
  [view.nvHost syncNativeViewsFromHost];
  CHECK(events_of(NV_SCROLL_EVENT_PREPARE, kPrepScroll).empty());

  [view.nvHost teardownSession];
}

static void test_uikit_fling_prepare_rect_helper() {
  auto expect_rect = [](const std::optional<nv::apple::ScrollPrepareRect> &r, float x, float y, float w, float h) {
    CHECK(r.has_value());
    if (r) {
      CHECK(std::abs(r->x - x) <= 0.01f && std::abs(r->y - y) <= 0.01f &&
            std::abs(r->width - w) <= 0.01f && std::abs(r->height - h) <= 0.01f);
    }
  };
  auto fling_v = [](float cur_y, float target_y) {
    return nv::apple::fling_prepare_rect(
        NV_SCROLL_AXES_VERTICAL, 0.0f, cur_y, 0.0f, target_y, 375.0f, 600.0f, 375.0f, 10000.0f);
  };

  // 1. Long vertical fling down: capped to 2 viewports ahead (1000..2800 = 1800pt), target untouched.
  CGPoint target = CGPointMake(0.0, 6000.0);
  const CGPoint origTarget = target;
  expect_rect(nv::apple::fling_prepare_rect(
                  NV_SCROLL_AXES_VERTICAL, 0.0f, 1000.0f, static_cast<float>(target.x),
                  static_cast<float>(target.y), 375.0f, 600.0f, 375.0f, 10000.0f),
              0.0f, 1000.0f, 375.0f, 1800.0f);
  CHECK(CGPointEqualToPoint(target, origTarget));

  // 2–4. Upward fling, short fling (< 2 viewports), and top/bottom content-bounds clamping.
  expect_rect(fling_v(3000.0f, 200.0f), 0.0f, 1800.0f, 375.0f, 1800.0f);
  expect_rect(fling_v(100.0f, 400.0f), 0.0f, 100.0f, 375.0f, 900.0f);
  expect_rect(fling_v(9000.0f, 15000.0f), 0.0f, 9000.0f, 375.0f, 1000.0f);
  expect_rect(fling_v(300.0f, -500.0f), 0.0f, 0.0f, 375.0f, 900.0f);

  // 5. Horizontal & Both axes respect nvScrollAxes.
  expect_rect(nv::apple::fling_prepare_rect(
                  NV_SCROLL_AXES_HORIZONTAL, 100.0f, 0.0f, 2000.0f, 2000.0f, 300.0f, 200.0f, 5000.0f, 5000.0f),
              100.0f, 0.0f, 900.0f, 200.0f);
  expect_rect(nv::apple::fling_prepare_rect(
                  NV_SCROLL_AXES_BOTH, 100.0f, 200.0f, 2000.0f, 2000.0f, 300.0f, 200.0f, 5000.0f, 5000.0f),
              100.0f, 200.0f, 900.0f, 600.0f);

  // 6. Non-extending, off-axis, at-boundary, and invalid inputs return nullopt.
  CHECK(!fling_v(500.0f, 500.0f).has_value());
  CHECK(!fling_v(9400.0f, 9400.0f).has_value());
  CHECK(!nv::apple::fling_prepare_rect(
      NV_SCROLL_AXES_VERTICAL, 0.0f, 0.0f, 800.0f, 0.0f, 375.0f, 600.0f, 2000.0f, 10000.0f).has_value());
  CHECK(!fling_v(0.0f, std::numeric_limits<float>::quiet_NaN()).has_value());
  CHECK(!nv::apple::fling_prepare_rect(
      NV_SCROLL_AXES_VERTICAL, 0.0f, 0.0f, 0.0f, 500.0f, 0.0f, 600.0f, 375.0f, 10000.0f).has_value());

  // 7. Rubber-band overscroll (`cur_y < 0` and `cur_y > maxY`) stays clamped to [0, content].
  expect_rect(fling_v(-100.0f, 0.0f), 0.0f, 0.0f, 375.0f, 600.0f);
  expect_rect(fling_v(-100.0f, 3000.0f), 0.0f, 0.0f, 375.0f, 1700.0f);
  CHECK(!fling_v(-100.0f, -200.0f).has_value());
  expect_rect(fling_v(9500.0f, 9400.0f), 0.0f, 9400.0f, 375.0f, 600.0f);
  expect_rect(fling_v(9500.0f, 7000.0f), 0.0f, 8300.0f, 375.0f, 1700.0f);
  CHECK(!fling_v(9500.0f, 9800.0f).has_value());
}

static void test_scroll_viewport_culling() {
  RCTNvMacComponentView *view = macos_test::make_view();
  auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
  auto defaults = []<size_t N>(const uint32_t (&d)[N]) {
    std::array<uint32_t, N> a{};
    std::copy(std::begin(d), std::end(d), a.begin());
    return a;
  };
  auto fbits = [](float v) { return std::bit_cast<uint32_t>(v); };

  constexpr uint32_t kScroll = 2u;
  constexpr uint32_t kRowCount = 20u;
  constexpr uint32_t kRowBase = 10u;
  constexpr uint32_t kLiveRow = kRowBase + 17u;    // y = 3400..3600, offscreen live-region
  constexpr uint32_t kOverlayRow = kRowBase + 18u; // y = 3600..3800, holds a hoisted overlay
  constexpr uint32_t kHoistedOverlay = 30u;
  constexpr uint32_t kHoistedChild = 31u;

  Nv02FrameBuilder f1(1u);
  f1.declare_core_tables().create_nodes({
      1u, kScroll,
      10u, 11u, 12u, 13u, 14u, 15u, 16u, 17u, 18u, 19u,
      20u, 21u, 22u, 23u, 24u, 25u, 26u, 27u, 28u, 29u,
      kHoistedOverlay, kHoistedChild,
  });
  auto sl = defaults(NV_TABLE_LAYOUT_DEFAULTS);
  f1.patch(slot(NV_TABLE_LAYOUT_KEY), kScroll,
           set_field(sl, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
               set_field(sl, NV_TABLE_LAYOUT_HEIGHT, fbits(200.0f)) |
               set_field(sl, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN),
           sl);
  auto sc = defaults(NV_TABLE_SCROLL_DEFAULTS);
  f1.patch(slot(NV_TABLE_SCROLL_KEY), kScroll,
           set_field(sc, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL), sc);

  for (uint32_t i = 0u; i < kRowCount; ++i) {
    const uint32_t rid = kRowBase + i;
    auto rl = defaults(NV_TABLE_LAYOUT_DEFAULTS);
    f1.patch(slot(NV_TABLE_LAYOUT_KEY), rid,
             set_field(rl, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
                 set_field(rl, NV_TABLE_LAYOUT_HEIGHT, fbits(200.0f)) |
                 set_field(rl, NV_TABLE_LAYOUT_FLEX_SHRINK, fbits(0.0f)),
             rl);
    f1.set_string(slot(NV_TABLE_TEXT_KEY), rid, NV_TABLE_TEXT_TEXT.word, "Row");
    if (rid == kLiveRow) {
      auto a11y = defaults(NV_TABLE_ACCESSIBILITY_DEFAULTS);
      f1.patch(slot(NV_TABLE_ACCESSIBILITY_KEY), rid,
               set_field(a11y, NV_TABLE_ACCESSIBILITY_LIVE, NV_ARIA_LIVE_POLITE), a11y);
    }
  }
  auto ovl = defaults(NV_TABLE_LAYOUT_DEFAULTS);
  f1.patch(slot(NV_TABLE_LAYOUT_KEY), kHoistedOverlay,
           set_field(ovl, NV_TABLE_LAYOUT_WIDTH, fbits(160.0f)) |
               set_field(ovl, NV_TABLE_LAYOUT_HEIGHT, fbits(80.0f)),
           ovl);
  auto ov = defaults(NV_TABLE_OVERLAY_DEFAULTS);
  f1.patch(slot(NV_TABLE_OVERLAY_KEY), kHoistedOverlay,
           set_field(ov, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN) |
               set_field(ov, NV_TABLE_OVERLAY_LAYER, static_cast<uint32_t>(NV_OVERLAY_LAYER_MODAL)),
           ov);
  auto ovcl = defaults(NV_TABLE_LAYOUT_DEFAULTS);
  f1.patch(slot(NV_TABLE_LAYOUT_KEY), kHoistedChild,
           set_field(ovcl, NV_TABLE_LAYOUT_WIDTH, fbits(120.0f)) |
               set_field(ovcl, NV_TABLE_LAYOUT_HEIGHT, fbits(40.0f)),
           ovcl);
  f1.set_string(slot(NV_TABLE_TEXT_KEY), kHoistedChild, NV_TABLE_TEXT_TEXT.word, "OverlayBody");

  f1.set_children(1u, {kScroll});
  f1.set_children(kScroll, {
      10u, 11u, 12u, 13u, 14u, 15u, 16u, 17u, 18u, 19u,
      20u, 21u, 22u, 23u, 24u, 25u, 26u, 27u, 28u, 29u,
  });
  f1.set_children(kOverlayRow, {kHoistedOverlay});
  f1.set_children(kHoistedOverlay, {kHoistedChild});
  const std::vector<uint8_t> bytes1 = f1.finish();
  CHECK([view.nvHost submitNv02Frame:[NSData dataWithBytes:bytes1.data() length:bytes1.size()]]);

  NSView *svRaw = [view nativeViewForNodeId:kScroll];
  CHECK([svRaw isKindOfClass:[NSScrollView class]]);
  NSScrollView *sv = (NSScrollView *)svRaw;
  // 1. Exact documentView contentSize driven from scene layout rects (20 * 200 = 4000pt).
  CHECK(std::abs(sv.documentView.frame.size.height - 4000.0) < 1.0);
  // 2. Onscreen + 1.0x overscan rows realized; far offscreen rows culled; live-region & hoisted
  //    overlay descendants remain realized.
  CHECK([view nativeViewForNodeId:kRowBase + 0u] != nil);
  CHECK([view nativeViewForNodeId:kRowBase + 1u] != nil);
  CHECK([view nativeViewForNodeId:kRowBase + 15u] == nil);
  CHECK([view nativeViewForNodeId:kRowBase + 19u] == nil);
  CHECK([view nativeViewForNodeId:kLiveRow] != nil);
  CHECK([view nativeViewForNodeId:kHoistedOverlay] != nil);
  CHECK([view nativeViewForNodeId:kHoistedChild] != nil);

  // 3. Live scroll to y = 3000 realizes Row 15 and recycles Row 0 while keeping contentSize exact
  //    and keeping hoisted overlay descendants realized.
  [sv.contentView scrollToPoint:NSMakePoint(0.0, 3000.0)];
  [sv reflectScrolledClipView:sv.contentView];
  CHECK([view nativeViewForNodeId:kRowBase + 15u] != nil);
  CHECK([view nativeViewForNodeId:kRowBase + 15u].superview == sv.documentView);
  CHECK([view nativeViewForNodeId:kRowBase + 0u] == nil);
  CHECK([view nativeViewForNodeId:kLiveRow] != nil);
  CHECK([view nativeViewForNodeId:kHoistedOverlay] != nil);
  CHECK([view nativeViewForNodeId:kHoistedChild] != nil);
  CHECK(std::abs(sv.documentView.frame.size.height - 4000.0) < 1.0);

  // 4. Programmatic seek back to y = 0 realizes Row 0 and culls Row 15 without dirtying row nodes.
  Nv02FrameBuilder f2(2u);
  auto sc2 = defaults(NV_TABLE_SCROLL_DEFAULTS);
  const uint32_t sc2_mask = set_field(sc2, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL) |
                            set_field(sc2, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, fbits(0.0f)) |
                            set_field(sc2, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  f2.patch(slot(NV_TABLE_SCROLL_KEY), kScroll, sc2_mask, sc2);
  const std::vector<uint8_t> bytes2 = f2.finish();
  CHECK([view.nvHost submitNv02Frame:[NSData dataWithBytes:bytes2.data() length:bytes2.size()]]);
  CHECK([view nativeViewForNodeId:kRowBase + 0u] != nil);
  CHECK([view nativeViewForNodeId:kRowBase + 15u] == nil);
  CHECK([view nativeViewForNodeId:kHoistedOverlay] != nil);
  CHECK([view nativeViewForNodeId:kHoistedChild] != nil);
  CHECK(std::abs(sv.documentView.frame.size.height - 4000.0) < 1.0);

  // 5. Out-of-range programmatic seek (y = 999999) clamps to max scroll (3800pt) and realizes
  //    bottom rows instead of blanking the viewport with an unclamped cull band.
  Nv02FrameBuilder f3(3u);
  auto sc3 = defaults(NV_TABLE_SCROLL_DEFAULTS);
  const uint32_t sc3_mask = set_field(sc3, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL) |
                            set_field(sc3, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, fbits(999999.0f)) |
                            set_field(sc3, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 2u);
  f3.patch(slot(NV_TABLE_SCROLL_KEY), kScroll, sc3_mask, sc3);
  const std::vector<uint8_t> bytes3 = f3.finish();
  CHECK([view.nvHost submitNv02Frame:[NSData dataWithBytes:bytes3.data() length:bytes3.size()]]);
  CHECK([view nativeViewForNodeId:kRowBase + 19u] != nil);
  CHECK([view nativeViewForNodeId:kRowBase + 0u] == nil);
  CHECK([view nativeViewForNodeId:kHoistedOverlay] != nil);
  CHECK([view nativeViewForNodeId:kHoistedChild] != nil);
  CHECK(std::abs(sv.documentView.frame.size.height - 4000.0) < 1.0);

  [view.nvHost teardownSession];
}

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_appkit_prepare_content_in_rect();
    test_mid_reconcile_same_transaction_drain();
    test_bounded_inline_reentrancy_termination();
    test_reentrant_render_frame_depth_and_clear_pending();
    test_uikit_fling_prepare_rect_helper();
    test_scroll_viewport_culling();
    std::printf("macos_scroll_prepare_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
