// AppKit `Scroll::paging` + `NV_SCROLL_EVENT_SNAP` parity suite:
// - Paging-enabled scroll container snaps to nearest viewport page multiple on
//   `NSScrollViewDidEndLiveScrollNotification` and emits `NV_SCROLL_EVENT_SNAP` with `(x, y, cw, ch)`.
// - Programmatic scroll updates (`nvUpdateScrollView:contentOffset:explicitSeek:`) emit zero snap events.
// - Paging without `NV_SCROLL_EVENT_SET_SNAP` still snaps visually and emits zero snap events.
// - Non-paging container with `NV_SCROLL_EVENT_SET_SNAP` neither snaps nor emits snap events.
// - Disabled paging container with `NV_SCROLL_EVENT_SET_SNAP` neither snaps nor emits snap events.
#include <nv/macos_shell/testing/harness.hpp>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <vector>

namespace {

constexpr uint32_t kPagingSnap = 2u;
constexpr uint32_t kPagingSnapChild = 3u;
constexpr uint32_t kPagingNoListener = 4u;
constexpr uint32_t kPagingNoListenerChild = 5u;
constexpr uint32_t kNoPagingSnap = 6u;
constexpr uint32_t kNoPagingSnapChild = 7u;
constexpr uint32_t kDisabledPagingSnap = 8u;
constexpr uint32_t kDisabledPagingSnapChild = 9u;
constexpr uint32_t kDisabledAncestor = 10u;
constexpr uint32_t kAncDisabledScroll = 11u;
constexpr uint32_t kAncDisabledScrollChild = 12u;

struct RecordedScroll {
  uint32_t event;
  uint32_t node;
  float x;
  float y;
  float cw;
  float ch;
};

struct ScrollSnapTestApp {
  static inline std::vector<RecordedScroll> g_events;
  std::vector<uint8_t> frame_;
  bool built_ = false;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }

  static NvAppHandle create(uint32_t) { return new ScrollSnapTestApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<ScrollSnapTestApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t) {
    auto *app = static_cast<ScrollSnapTestApp *>(h);
    if (app->built_) return NvBufferSlice{nullptr, 0u};
    app->built_ = true;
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
    auto defaults_inter = []() {
      std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> a{};
      std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS), a.begin());
      return a;
    };
    auto fbits = [](float v) { return std::bit_cast<uint32_t>(v); };

    Nv02FrameBuilder b(1u);
    b.declare_core_tables().create_nodes({1u, kPagingSnap, kPagingSnapChild, kPagingNoListener, kPagingNoListenerChild,
                                          kNoPagingSnap, kNoPagingSnapChild, kDisabledPagingSnap,
                                          kDisabledPagingSnapChild, kDisabledAncestor, kAncDisabledScroll,
                                          kAncDisabledScrollChild});
    auto root_lay = defaults_lay();
    b.patch(slot(NV_TABLE_LAYOUT_KEY), 1u,
            set_field(root_lay, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN), root_lay);

    auto add_scroller = [&](uint32_t sc_id, uint32_t child_id, bool paging, uint32_t ev_mask, bool disabled) {
      auto sl = defaults_lay();
      b.patch(slot(NV_TABLE_LAYOUT_KEY), sc_id,
              set_field(sl, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
                  set_field(sl, NV_TABLE_LAYOUT_HEIGHT, fbits(100.0f)),
              sl);
      auto sc = defaults_scroll();
      uint32_t sc_mask = set_field(sc, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL) |
                         set_field(sc, NV_TABLE_SCROLL_PAGING, paging ? 1u : 0u);
      sc[NV_TABLE_SCROLL_EVENTS_WORD] = ev_mask;
      sc_mask |= 1u << NV_TABLE_SCROLL_EVENTS_WORD;
      b.patch(slot(NV_TABLE_SCROLL_KEY), sc_id, sc_mask, sc);
      if (disabled) {
        auto inter = defaults_inter();
        b.patch(slot(NV_TABLE_INTERACTION_KEY), sc_id, set_field(inter, NV_TABLE_INTERACTION_DISABLED, 1u), inter);
      }
      auto cl = defaults_lay();
      b.patch(slot(NV_TABLE_LAYOUT_KEY), child_id,
              set_field(cl, NV_TABLE_LAYOUT_WIDTH, fbits(900.0f)) |
                  set_field(cl, NV_TABLE_LAYOUT_HEIGHT, fbits(100.0f)) |
                  set_field(cl, NV_TABLE_LAYOUT_FLEX_SHRINK, fbits(0.0f)),
              cl);
      b.set_children(sc_id, {child_id});
    };

    add_scroller(kPagingSnap, kPagingSnapChild, true, NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_SNAP, false);
    add_scroller(kPagingNoListener, kPagingNoListenerChild, true, NV_SCROLL_EVENT_SET_SCROLL, false);
    add_scroller(kNoPagingSnap, kNoPagingSnapChild, false, NV_SCROLL_EVENT_SET_SNAP, false);
    add_scroller(kDisabledPagingSnap, kDisabledPagingSnapChild, true, NV_SCROLL_EVENT_SET_SNAP, true);
    {
      auto al = defaults_lay();
      b.patch(slot(NV_TABLE_LAYOUT_KEY), kDisabledAncestor,
              set_field(al, NV_TABLE_LAYOUT_WIDTH, fbits(300.0f)) |
                  set_field(al, NV_TABLE_LAYOUT_HEIGHT, fbits(100.0f)),
              al);
      auto ai = defaults_inter();
      b.patch(slot(NV_TABLE_INTERACTION_KEY), kDisabledAncestor, set_field(ai, NV_TABLE_INTERACTION_DISABLED, 1u), ai);
      add_scroller(kAncDisabledScroll, kAncDisabledScrollChild, true, NV_SCROLL_EVENT_SET_SNAP, false);
      b.set_children(kDisabledAncestor, {kAncDisabledScroll});
    }
    b.set_children(1u, {kPagingSnap, kPagingNoListener, kNoPagingSnap, kDisabledPagingSnap, kDisabledAncestor});

    app->frame_ = b.finish();
    return NvBufferSlice{app->frame_.data(), app->frame_.size()};
  }

  static uint32_t dispatch_events(NvAppHandle, NvEventBatch batch) {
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
      }
    }
    return 0u;
  }
};

std::vector<RecordedScroll> snap_events_for(uint32_t node) {
  std::vector<RecordedScroll> out;
  for (const RecordedScroll &e : ScrollSnapTestApp::g_events) {
    if (e.event == NV_SCROLL_EVENT_SNAP && e.node == node) out.push_back(e);
  }
  return out;
}

void spin() {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
}

void simulate_user_scroll_and_end(NSScrollView *sv, CGFloat x) {
  [sv.contentView scrollToPoint:NSMakePoint(x, 0.0)];
  [sv reflectScrolledClipView:sv.contentView];
  [[NSNotificationCenter defaultCenter] postNotificationName:NSScrollViewDidEndLiveScrollNotification object:sv];
  spin();
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 500)];
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 500)
                                                   styleMask:NSWindowStyleMaskTitled
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.contentView = view;
    [view layoutSubtreeIfNeeded];
    CHECK([view.nvHost attachInterface:&ScrollSnapTestApp::get_interface surfaceId:1u]);
    [view.nvHost updateSurfaceWidth:400.0f height:500.0f scaleFactor:1.0f];
    spin();

    // 1. Paging + Snap listener: live scroll end snaps 180 -> 300 and emits NV_SCROLL_EVENT_SNAP.
    NSScrollView *sv1 = (NSScrollView *)[view nativeViewForNodeId:kPagingSnap];
    CHECK([sv1 isKindOfClass:[NSScrollView class]]);
    ScrollSnapTestApp::g_events.clear();
    simulate_user_scroll_and_end(sv1, 180.0);
    CHECK(std::abs(sv1.contentView.bounds.origin.x - 300.0) <= 0.5);
    {
      const auto snaps = snap_events_for(kPagingSnap);
      CHECK(snaps.size() == 1u);
      if (snaps.size() == 1u) {
        CHECK(std::abs(snaps[0].x - 300.0f) <= 0.5f && std::abs(snaps[0].y) <= 0.5f);
        CHECK(std::abs(snaps[0].cw - 900.0f) <= 0.5f && std::abs(snaps[0].ch - 100.0f) <= 0.5f);
      }
    }

    // 2. Programmatic scroll update emits ZERO NV_SCROLL_EVENT_SNAP events.
    ScrollSnapTestApp::g_events.clear();
    CHECK([view nvUpdateScrollView:sv1 contentOffset:CGPointMake(600.0, 0.0) explicitSeek:YES]);
    spin();
    CHECK(std::abs(sv1.contentView.bounds.origin.x - 600.0) <= 0.5);
    CHECK(snap_events_for(kPagingSnap).empty());

    // 3. Paging without NV_SCROLL_EVENT_SET_SNAP still snaps visually, emits ZERO snap events.
    NSScrollView *sv2 = (NSScrollView *)[view nativeViewForNodeId:kPagingNoListener];
    CHECK([sv2 isKindOfClass:[NSScrollView class]]);
    ScrollSnapTestApp::g_events.clear();
    simulate_user_scroll_and_end(sv2, 180.0);
    CHECK(std::abs(sv2.contentView.bounds.origin.x - 300.0) <= 0.5);
    CHECK(snap_events_for(kPagingNoListener).empty());

    // 4. Non-paging container with snap listener neither snaps nor emits snap events.
    NSScrollView *sv3 = (NSScrollView *)[view nativeViewForNodeId:kNoPagingSnap];
    CHECK([sv3 isKindOfClass:[NSScrollView class]]);
    ScrollSnapTestApp::g_events.clear();
    simulate_user_scroll_and_end(sv3, 180.0);
    CHECK(std::abs(sv3.contentView.bounds.origin.x - 180.0) <= 0.5);
    CHECK(snap_events_for(kNoPagingSnap).empty());

    // 5. Disabled paging container with snap listener neither snaps nor emits snap events.
    NSScrollView *sv4 = (NSScrollView *)[view nativeViewForNodeId:kDisabledPagingSnap];
    CHECK([sv4 isKindOfClass:[NSScrollView class]]);
    ScrollSnapTestApp::g_events.clear();
    simulate_user_scroll_and_end(sv4, 180.0);
    CHECK(std::abs(sv4.contentView.bounds.origin.x - 180.0) <= 0.5);
    CHECK(snap_events_for(kDisabledPagingSnap).empty());

    // 6. Scroll view inside a disabled ancestor neither snaps visually nor emits snap events.
    NSScrollView *sv5 = (NSScrollView *)[view nativeViewForNodeId:kAncDisabledScroll];
    CHECK([sv5 isKindOfClass:[NSScrollView class]]);
    ScrollSnapTestApp::g_events.clear();
    simulate_user_scroll_and_end(sv5, 180.0);
    CHECK(std::abs(sv5.contentView.bounds.origin.x - 180.0) <= 0.5);
    CHECK(snap_events_for(kAncDisabledScroll).empty());

    // 7. Explicit programmatic seek mid-live-scroll suppresses subsequent DidEndLiveScroll snap
    //    (even when seeking to the current offset), and a fresh live scroll restores snapping.
    ScrollSnapTestApp::g_events.clear();
    [[NSNotificationCenter defaultCenter] postNotificationName:NSScrollViewWillStartLiveScrollNotification object:sv1];
    [sv1.contentView scrollToPoint:NSMakePoint(180.0, 0.0)];
    [sv1 reflectScrolledClipView:sv1.contentView];
    CHECK([view nvUpdateScrollView:sv1 contentOffset:CGPointMake(180.0, 0.0) explicitSeek:YES]);
    [[NSNotificationCenter defaultCenter] postNotificationName:NSScrollViewDidEndLiveScrollNotification object:sv1];
    spin();
    CHECK(std::abs(sv1.contentView.bounds.origin.x - 180.0) <= 0.5);
    CHECK(snap_events_for(kPagingSnap).empty());

    // Seek to a distinct offset mid-live-scroll also suppresses snap.
    [[NSNotificationCenter defaultCenter] postNotificationName:NSScrollViewWillStartLiveScrollNotification object:sv1];
    [sv1.contentView scrollToPoint:NSMakePoint(180.0, 0.0)];
    [sv1 reflectScrolledClipView:sv1.contentView];
    CHECK([view nvUpdateScrollView:sv1 contentOffset:CGPointMake(450.0, 0.0) explicitSeek:YES]);
    [[NSNotificationCenter defaultCenter] postNotificationName:NSScrollViewDidEndLiveScrollNotification object:sv1];
    spin();
    CHECK(std::abs(sv1.contentView.bounds.origin.x - 450.0) <= 0.5);
    CHECK(snap_events_for(kPagingSnap).empty());

    // Fresh live scroll clears suppression and snaps normally.
    [[NSNotificationCenter defaultCenter] postNotificationName:NSScrollViewWillStartLiveScrollNotification object:sv1];
    simulate_user_scroll_and_end(sv1, 180.0);
    CHECK(std::abs(sv1.contentView.bounds.origin.x - 300.0) <= 0.5);
    CHECK(snap_events_for(kPagingSnap).size() == 1u);

    // 8. `dispatchScrollSnapOnNodeId:` re-verifies live scene state (paging, listener, enabled, liveness).
    ScrollSnapTestApp::g_events.clear();
    [view.nvHost dispatchScrollSnapOnNodeId:kNoPagingSnap x:300.0f y:0.0f contentWidth:900.0f contentHeight:100.0f];
    [view.nvHost dispatchScrollSnapOnNodeId:kPagingNoListener x:300.0f y:0.0f contentWidth:900.0f contentHeight:100.0f];
    [view.nvHost dispatchScrollSnapOnNodeId:kDisabledPagingSnap x:300.0f y:0.0f contentWidth:900.0f contentHeight:100.0f];
    [view.nvHost dispatchScrollSnapOnNodeId:kAncDisabledScroll x:300.0f y:0.0f contentWidth:900.0f contentHeight:100.0f];
    [view.nvHost dispatchScrollSnapOnNodeId:999u x:300.0f y:0.0f contentWidth:900.0f contentHeight:100.0f];
    spin();
    CHECK(ScrollSnapTestApp::g_events.empty());

    [view.nvHost teardownSession];

    // 9. Fading edges mask `contentView.layer` (never `scrollView.layer` or sibling `NSScroller`s)
    //    and respect RTL horizontal scroll coordinates.
    {
      CALayer *contentLayer = [CALayer layer];
      contentLayer.frame = CGRectMake(0.0, 0.0, 600.0, 200.0);
      auto edgeAlpha = [](CAGradientLayer *g, NSUInteger idx) -> double {
        if (g == nil || idx >= g.colors.count) return -1.0;
        return CGColorGetAlpha((__bridge CGColorRef)g.colors[idx]);
      };
      // RTL horizontal start (native offset = maxX = 400 -> core_x = 0): left fades (alpha 0), right stays crisp (alpha 1).
      nv::apple::apply_scroll_fading_edge_mask(
          contentLayer, NV_SCROLL_AXES_HORIZONTAL, 40.0f, CGSizeMake(200.0, 100.0),
          CGPointMake(400.0, 0.0), CGSizeMake(600.0, 100.0), true);
      CHECK([contentLayer.mask isKindOfClass:[CAGradientLayer class]]);
      CAGradientLayer *g = (CAGradientLayer *)contentLayer.mask;
      CHECK(std::abs(edgeAlpha(g, 0u) - 0.0) < 0.01);
      CHECK(std::abs(edgeAlpha(g, 3u) - 1.0) < 0.01);
      CHECK(std::abs(g.frame.origin.x - 400.0) < 0.01);
      // RTL horizontal end (native offset = 0 -> core_x = -400): left crisp (alpha 1), right fades (alpha 0).
      nv::apple::apply_scroll_fading_edge_mask(
          contentLayer, NV_SCROLL_AXES_HORIZONTAL, 40.0f, CGSizeMake(200.0, 100.0),
          CGPointMake(0.0, 0.0), CGSizeMake(600.0, 100.0), true);
      CHECK(contentLayer.mask == g);  // reused CAGradientLayer, zero steady-state allocation
      CHECK(std::abs(edgeAlpha(g, 0u) - 1.0) < 0.01);
      CHECK(std::abs(edgeAlpha(g, 3u) - 0.0) < 0.01);
      // Clearing fade length removes the mask.
      nv::apple::apply_scroll_fading_edge_mask(
          contentLayer, NV_SCROLL_AXES_HORIZONTAL, 0.0f, CGSizeMake(200.0, 100.0),
          CGPointMake(0.0, 0.0), CGSizeMake(600.0, 100.0), true);
      CHECK(contentLayer.mask == nil);

      // Mounted AppKit `NvMacScrollView`: fading mask stays strictly on `contentView.layer`,
      // leaving `scrollView.layer` and sibling `NSScroller`s untouched.
      nv::apple::NodeView scrollNode{};
      scrollNode.node_id = 50u;
      scrollNode.kind = nv::apple::NodeKind::Scroll;
      scrollNode.scroll_axes = NV_SCROLL_AXES_VERTICAL;
      scrollNode.scrollbars = NV_SCROLLBARS_ALWAYS;
      scrollNode.scroll_fading_edge_length = 30.0f;
      NSScrollView *macScroll = (NSScrollView *)[view nvCreateNativeViewForNode:scrollNode];
      CHECK([macScroll isKindOfClass:[NSScrollView class]]);
      macScroll.frame = NSMakeRect(0.0, 0.0, 200.0, 100.0);
      [view nvUpdateScrollView:macScroll contentSize:CGSizeMake(200.0, 400.0)];
      [view nvUpdateNativeView:macScroll forNode:scrollNode];
      CHECK(macScroll.layer.mask == nil);
      CHECK([macScroll.contentView.layer.mask isKindOfClass:[CAGradientLayer class]]);
      CHECK(macScroll.verticalScroller == nil || macScroll.verticalScroller.layer.mask == nil);
      [view nvWillDestroyNativeView:macScroll forNodeId:scrollNode.node_id];
    }

    // 10. `sync_scroll_layer_masks` keeps `clip_path`, `border_shape`, and `mask_image` pinned to
    //     the scroll viewport on scroll/resize (even when `fading_edge_length == 0`) and is a no-op
    //     when no mask is attached.
    {
      CALayer *scrollLayer = [CALayer layer];
      scrollLayer.frame = CGRectMake(0.0, 0.0, 200.0, 100.0);
      nv::apple::sync_scroll_layer_masks(scrollLayer, CGSizeMake(200.0, 100.0), CGPointMake(25.0, 60.0));
      CHECK(scrollLayer.mask == nil);

      const auto rrect = nv::host::encode_continuous_rrect_box_shape(16.0f);
      const std::array<uint8_t, 4> capsule{3u, 0u, 0u, 0u};
      const std::array<uint32_t, 7> linMaskWords{
          1u, std::bit_cast<uint32_t>(180.0f), 2u,
          std::bit_cast<uint32_t>(0.0f), 0xFF000000u,
          std::bit_cast<uint32_t>(1.0f), 0u,
      };
      const std::span<const uint8_t> linMaskBytes(
          reinterpret_cast<const uint8_t *>(linMaskWords.data()), sizeof(linMaskWords));

      // clip_path alone stays pinned to scroll offset.
      nv::apple::apply_clip_path_mask(scrollLayer, rrect, CGSizeMake(200.0, 100.0));
      CHECK([scrollLayer.mask isKindOfClass:[CAShapeLayer class]]);
      nv::apple::sync_scroll_layer_masks(scrollLayer, CGSizeMake(200.0, 100.0), CGPointMake(35.0, 80.0));
      CHECK(std::abs(scrollLayer.mask.frame.origin.x - 35.0) < 0.01);
      CHECK(std::abs(scrollLayer.mask.frame.origin.y - 80.0) < 0.01);
      CHECK(std::abs(scrollLayer.mask.frame.size.width - 200.0) < 0.01);
      CHECK(std::abs(scrollLayer.mask.frame.size.height - 100.0) < 0.01);

      // border_shape + clip_path + mask_image compose with outer mask pinned at scroll offset and
      // inner chained masks anchored at (0, 0) in outer mask space across repeated scroll ticks
      // (regression guard against cached-layer mask cycles in `nv_reconcile_layer_mask`).
      nv::apple::apply_box_shape_mask(scrollLayer, capsule, true, 2.0f, CGSizeMake(200.0, 100.0));
      nv::apple::apply_mask_image_mask(scrollLayer, linMaskBytes, CGSizeMake(200.0, 100.0));
      const std::array<CGPoint, 5> scrollOffsets{
          CGPointMake(12.0, 95.0), CGPointMake(24.0, 110.0), CGPointMake(36.0, 145.0),
          CGPointMake(0.0, 200.0), CGPointMake(18.0, 64.0),
      };
      for (const CGPoint off : scrollOffsets) {
        nv::apple::sync_scroll_layer_masks(scrollLayer, CGSizeMake(220.0, 130.0), off);
        CALayer *outer = scrollLayer.mask;
        CHECK(outer != nil && outer.mask != nil && outer.mask.mask != nil && outer.mask.mask.mask == nil);
        CHECK(std::abs(outer.frame.origin.x - off.x) < 0.01);
        CHECK(std::abs(outer.frame.origin.y - off.y) < 0.01);
        CHECK(std::abs(outer.frame.size.width - 220.0) < 0.01);
        CHECK(std::abs(outer.frame.size.height - 130.0) < 0.01);
        CHECK(std::abs(outer.mask.frame.origin.x) < 0.01 && std::abs(outer.mask.frame.origin.y) < 0.01);
        CHECK(std::abs(outer.mask.mask.frame.origin.x) < 0.01 && std::abs(outer.mask.mask.frame.origin.y) < 0.01);
      }

      // mask_image alone stays pinned on subsequent scroll offset update.
      nv::apple::apply_clip_path_mask(scrollLayer, {}, CGSizeMake(220.0, 130.0));
      nv::apple::apply_box_shape_mask(scrollLayer, {}, false, 0.0f, CGSizeMake(220.0, 130.0));
      nv::apple::sync_scroll_layer_masks(scrollLayer, CGSizeMake(220.0, 130.0), CGPointMake(48.0, 140.0));
      CHECK(scrollLayer.mask != nil);
      CHECK(std::abs(scrollLayer.mask.frame.origin.x - 48.0) < 0.01);
      CHECK(std::abs(scrollLayer.mask.frame.origin.y - 140.0) < 0.01);
      nv::apple::remove_layer_style(scrollLayer);
      CHECK(scrollLayer.mask == nil);
    }

    std::printf("macos_scroll_snap_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
