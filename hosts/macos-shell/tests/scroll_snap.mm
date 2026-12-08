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
                                          kDisabledPagingSnapChild});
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
    b.set_children(1u, {kPagingSnap, kPagingNoListener, kNoPagingSnap, kDisabledPagingSnap});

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

    [view.nvHost teardownSession];
    std::printf("macos_scroll_snap_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
