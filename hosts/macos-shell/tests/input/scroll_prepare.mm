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
  static inline uint32_t g_render_seq = 0u;

  std::vector<uint8_t> frame_;
  uint64_t frame_seq_ = 0u;
  bool built_ = false;
  bool dirty_ = false;
  bool prepared_item_mounted_ = false;
  uint32_t bg_toggle_ = 0u;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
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
    auto defaults_lay = []() {
      std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> a{};
      std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), a.begin());
      return a;
    };
    auto defaults_scroll = []() {
      std::array<uint32_t, NV_TABLE_SCROLL_WORDS> a{};
      std::copy(std::begin(NV_TABLE_SCROLL_DEFAULTS), std::end(NV_TABLE_SCROLL_DEFAULTS), a.begin());
      return a;
    };
    auto defaults_vis = []() {
      std::array<uint32_t, NV_TABLE_VISUAL_WORDS> a{};
      std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), a.begin());
      return a;
    };
    auto fbits = [](float v) { return std::bit_cast<uint32_t>(v); };

    Nv02FrameBuilder b(++app->frame_seq_);
    if (initial) {
      b.declare_core_tables().create_nodes({1u, kPrepScroll, kPrepChild, kUnsubScroll, kUnsubChild});
      auto root_lay = defaults_lay();
      b.patch(slot(NV_TABLE_LAYOUT_KEY), 1u,
              set_field(root_lay, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN), root_lay);

      auto add_scroller = [&](uint32_t sc_id, uint32_t child_id, uint32_t ev_mask) {
        auto sl = defaults_lay();
        b.patch(slot(NV_TABLE_LAYOUT_KEY), sc_id,
                set_field(sl, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
                    set_field(sl, NV_TABLE_LAYOUT_HEIGHT, fbits(200.0f)),
                sl);
        auto sc = defaults_scroll();
        uint32_t sc_mask = set_field(sc, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
        sc[NV_TABLE_SCROLL_EVENTS_WORD] = ev_mask;
        sc_mask |= 1u << NV_TABLE_SCROLL_EVENTS_WORD;
        b.patch(slot(NV_TABLE_SCROLL_KEY), sc_id, sc_mask, sc);

        auto cl = defaults_lay();
        b.patch(slot(NV_TABLE_LAYOUT_KEY), child_id,
                set_field(cl, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
                    set_field(cl, NV_TABLE_LAYOUT_HEIGHT, fbits(2000.0f)) |
                    set_field(cl, NV_TABLE_LAYOUT_FLEX_SHRINK, fbits(0.0f)),
                cl);
        b.set_children(sc_id, {child_id});
      };

      add_scroller(kPrepScroll, kPrepChild, NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_PREPARE);
      add_scroller(kUnsubScroll, kUnsubChild, NV_SCROLL_EVENT_SET_SCROLL);
      b.set_children(1u, {kPrepScroll, kUnsubScroll});
    } else {
      if (g_mount_prepared_item_on_prepare && !app->prepared_item_mounted_) {
        app->prepared_item_mounted_ = true;
        b.create_nodes({kPreparedItem});
        auto il = defaults_lay();
        b.patch(slot(NV_TABLE_LAYOUT_KEY), kPreparedItem,
                set_field(il, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
                    set_field(il, NV_TABLE_LAYOUT_HEIGHT, fbits(100.0f)) |
                    set_field(il, NV_TABLE_LAYOUT_FLEX_SHRINK, fbits(0.0f)),
                il);
        b.set_children(kPrepScroll, {kPrepChild, kPreparedItem});
      }
      if (g_dirty_scroll_on_prepare) {
        app->bg_toggle_ ^= 1u;
        auto vis = defaults_vis();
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
      if (ev.table == NV_TABLE_SCROLL_KEY) {
        g_events.push_back(RecordedScroll{
            ev.event,
            ev.node & 0x00FFFFFFu,
            nv::host::event_payload_f32(ev, 0u),
            nv::host::event_payload_f32(ev, 1u),
            nv::host::event_payload_f32(ev, 2u),
            nv::host::event_payload_f32(ev, 3u),
        });
        if (ev.event == NV_SCROLL_EVENT_PREPARE) {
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
@end

@implementation NvScrollPrepareHookView
- (void)nvUpdateNativeView:(NSView *)view forNode:(const nv::apple::NodeView &)node {
  [super nvUpdateNativeView:view forNode:node];
  if (self.onUpdateNode != nil) {
    self.onUpdateNode(node.node_id);
  }
}
@end

static void test_appkit_prepare_content_in_rect() {
  ScrollPrepareTestApp::g_events.clear();
  ScrollPrepareTestApp::g_mount_prepared_item_on_prepare = false;
  ScrollPrepareTestApp::g_dirty_scroll_on_prepare = false;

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

  [view.nvHost teardownSession];
}

static void test_mid_reconcile_same_transaction_drain() {
  ScrollPrepareTestApp::g_events.clear();
  ScrollPrepareTestApp::g_mount_prepared_item_on_prepare = true;
  ScrollPrepareTestApp::g_dirty_scroll_on_prepare = false;

  NvScrollPrepareHookView *view = [[NvScrollPrepareHookView alloc] initWithFrame:NSMakeRect(0, 0, 400, 500)];
  __weak NvScrollPrepareHookView *weakView = view;
  __block bool injected = false;
  __block bool sawReconciling = false;
  view.onUpdateNode = ^(uint32_t nodeId) {
    NvScrollPrepareHookView *strong = weakView;
    if (strong == nil || injected || nodeId != kPrepScroll) return;
    sawReconciling = strong.nvHost.isReconciling == YES;
    injected = true;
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
  ScrollPrepareTestApp::g_events.clear();
  ScrollPrepareTestApp::g_mount_prepared_item_on_prepare = false;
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

static void test_uikit_fling_prepare_rect_helper() {
  // 1. Long vertical fling down: capped to 2 viewports ahead (1000..2800 = 1800pt).
  {
    CGPoint target = CGPointMake(0.0, 6000.0);
    const CGPoint origTarget = target;
    const auto r = nv::apple::fling_prepare_rect(
        NV_SCROLL_AXES_VERTICAL, 0.0f, 1000.0f, static_cast<float>(target.x), static_cast<float>(target.y),
        375.0f, 600.0f, 375.0f, 10000.0f);
    CHECK(CGPointEqualToPoint(target, origTarget));
    CHECK(r.has_value());
    if (r) {
      CHECK(std::abs(r->x - 0.0f) <= 0.01f);
      CHECK(std::abs(r->y - 1000.0f) <= 0.01f);
      CHECK(std::abs(r->width - 375.0f) <= 0.01f);
      CHECK(std::abs(r->height - 1800.0f) <= 0.01f);
    }
  }

  // 2. Long vertical fling up: extends 2 viewports upward (1800..3600 = 1800pt).
  {
    const auto r = nv::apple::fling_prepare_rect(
        NV_SCROLL_AXES_VERTICAL, 0.0f, 3000.0f, 0.0f, 200.0f, 375.0f, 600.0f, 375.0f, 10000.0f);
    CHECK(r.has_value());
    if (r) {
      CHECK(std::abs(r->y - 1800.0f) <= 0.01f);
      CHECK(std::abs(r->height - 1800.0f) <= 0.01f);
    }
  }

  // 3. Short vertical fling (< 2 viewports): only covers runway through target + viewport.
  {
    const auto r = nv::apple::fling_prepare_rect(
        NV_SCROLL_AXES_VERTICAL, 0.0f, 100.0f, 0.0f, 400.0f, 375.0f, 600.0f, 375.0f, 10000.0f);
    CHECK(r.has_value());
    if (r) {
      CHECK(std::abs(r->y - 100.0f) <= 0.01f);
      CHECK(std::abs(r->height - 900.0f) <= 0.01f);
    }
  }

  // 4. Clamped to content bounds near bottom and near top.
  {
    const auto bottom = nv::apple::fling_prepare_rect(
        NV_SCROLL_AXES_VERTICAL, 0.0f, 9000.0f, 0.0f, 15000.0f, 375.0f, 600.0f, 375.0f, 10000.0f);
    CHECK(bottom.has_value());
    if (bottom) {
      CHECK(std::abs(bottom->y - 9000.0f) <= 0.01f);
      CHECK(std::abs(bottom->height - 1000.0f) <= 0.01f);
    }
    const auto top = nv::apple::fling_prepare_rect(
        NV_SCROLL_AXES_VERTICAL, 0.0f, 300.0f, 0.0f, -500.0f, 375.0f, 600.0f, 375.0f, 10000.0f);
    CHECK(top.has_value());
    if (top) {
      CHECK(std::abs(top->y - 0.0f) <= 0.01f);
      CHECK(std::abs(top->height - 900.0f) <= 0.01f);
    }
  }

  // 5. Horizontal & Both axes respect nvScrollAxes.
  {
    const auto horiz = nv::apple::fling_prepare_rect(
        NV_SCROLL_AXES_HORIZONTAL, 100.0f, 0.0f, 2000.0f, 2000.0f, 300.0f, 200.0f, 5000.0f, 5000.0f);
    CHECK(horiz.has_value());
    if (horiz) {
      CHECK(std::abs(horiz->x - 100.0f) <= 0.01f);
      CHECK(std::abs(horiz->width - 900.0f) <= 0.01f);
      CHECK(std::abs(horiz->y - 0.0f) <= 0.01f);
      CHECK(std::abs(horiz->height - 200.0f) <= 0.01f);
    }
    const auto both = nv::apple::fling_prepare_rect(
        NV_SCROLL_AXES_BOTH, 100.0f, 200.0f, 2000.0f, 2000.0f, 300.0f, 200.0f, 5000.0f, 5000.0f);
    CHECK(both.has_value());
    if (both) {
      CHECK(std::abs(both->x - 100.0f) <= 0.01f);
      CHECK(std::abs(both->width - 900.0f) <= 0.01f);
      CHECK(std::abs(both->y - 200.0f) <= 0.01f);
      CHECK(std::abs(both->height - 600.0f) <= 0.01f);
    }
  }

  // 6. Non-extending, off-axis, at-boundary, and invalid inputs return nullopt.
  CHECK(!nv::apple::fling_prepare_rect(
      NV_SCROLL_AXES_VERTICAL, 0.0f, 500.0f, 0.0f, 500.0f, 375.0f, 600.0f, 375.0f, 10000.0f).has_value());
  CHECK(!nv::apple::fling_prepare_rect(
      NV_SCROLL_AXES_VERTICAL, 0.0f, 9400.0f, 0.0f, 9400.0f, 375.0f, 600.0f, 375.0f, 10000.0f).has_value());
  CHECK(!nv::apple::fling_prepare_rect(
      NV_SCROLL_AXES_VERTICAL, 0.0f, 0.0f, 800.0f, 0.0f, 375.0f, 600.0f, 2000.0f, 10000.0f).has_value());
  CHECK(!nv::apple::fling_prepare_rect(
      NV_SCROLL_AXES_VERTICAL, 0.0f, 0.0f, 0.0f, std::numeric_limits<float>::quiet_NaN(),
      375.0f, 600.0f, 375.0f, 10000.0f).has_value());
  CHECK(!nv::apple::fling_prepare_rect(
      NV_SCROLL_AXES_VERTICAL, 0.0f, 0.0f, 0.0f, 500.0f, 0.0f, 600.0f, 375.0f, 10000.0f).has_value());
}

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_appkit_prepare_content_in_rect();
    test_mid_reconcile_same_transaction_drain();
    test_bounded_inline_reentrancy_termination();
    test_uikit_fling_prepare_rect_helper();
    std::printf("macos_scroll_prepare_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
