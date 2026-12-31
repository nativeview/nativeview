// A window that changes its size changes the size of the scroll views in it. AppKit pulls the ones that were at their end
// back to the new end. The runtime does the same and tells the app, so the pull itself must not count as a scroll of the
// user: the app hears about it once, and about the others not at all.
#include <nv/macos_shell/testing/harness.hpp>

#include <cmath>
#include <map>
#include <vector>

namespace {

using nv::host::length_percent;
using nv::host::length_points;
using nv::host::Nv02Writer;
using macos_test::near;

/// Each of them is as wide as the window and a fifth as high.
enum Scroller : uint32_t { kDown = 2u, kAcross = 3u, kAcrossRtl = 4u, kAcrossRtlAtStart = 5u, kInTheMiddle = 6u };
constexpr uint32_t kContentOf = 10u;  // + the number of its scroller
constexpr float kContent = 2000.0f;

struct Told {
  float x, y;
};

struct ScrollViewportApp {
  static inline std::map<uint32_t, std::vector<Told>> told;
  Nv02Writer writer;
  bool is_built = false;

  static const void *get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
  }
  static NvAppHandle create(uint32_t) { return new ScrollViewportApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<ScrollViewportApp *>(h); }

  static NvBufferSlice render(NvAppHandle h, uint64_t) {
    auto *app = static_cast<ScrollViewportApp *>(h);
    if (app->is_built) return NvBufferSlice{nullptr, 0u};
    app->is_built = true;
    Nv02Writer &w = app->writer;
    w.create(1u);
    CHECK(w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN));
    std::vector<uint32_t> scrollers;
    for (const uint32_t node : {kDown, kAcross, kAcrossRtl, kAcrossRtlAtStart, kInTheMiddle}) {
      const uint32_t content = node + kContentOf;
      const bool is_down = node == kDown || node == kInTheMiddle, is_rtl = node == kAcrossRtl || node == kAcrossRtlAtStart;
      w.create(node);
      w.create(content);
      w.set_children(node, std::vector<uint32_t>{content});
      CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_percent(100.0f)));
      CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_percent(20.0f)));
      CHECK(w.set_f32(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f));
      if (is_rtl) CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL));
      CHECK(w.set(node, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES,
                  is_down ? NV_SCROLL_AXES_VERTICAL : NV_SCROLL_AXES_HORIZONTAL));
      CHECK(w.set_events(node, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD, NV_SCROLL_EVENT_SET_SCROLL));
      CHECK(w.set(content, NV_TABLE_LAYOUT_DESC, is_down ? NV_TABLE_LAYOUT_HEIGHT : NV_TABLE_LAYOUT_WIDTH,
                  length_points(kContent)));
      CHECK(w.set_f32(content, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f));
      scrollers.push_back(node);
    }
    w.set_children(1u, scrollers);
    const std::span<const uint8_t> frame = w.finish(1u);
    return NvBufferSlice{frame.data(), frame.size()};
  }

  static uint32_t dispatch_events(NvAppHandle, NvEventBatch batch) {
    for (const NvEvent &ev : nv::host::batch_events(batch)) {
      if (ev.table != NV_TABLE_SCROLL_KEY || ev.event != NV_SCROLL_EVENT_SCROLL) continue;
      told[ev.node & 0x00FFFFFFu].push_back(
          Told{nv::host::event_payload_f32(ev, 0u), nv::host::event_payload_f32(ev, 1u)});
    }
    return 0u;
  }
};

struct Window {
  RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 500)];
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 500)
                                                 styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskResizable
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];

  Window() {
    window.contentView = view;
    CHECK([view.nvHost attachInterface:&ScrollViewportApp::get_interface surfaceId:1u]);
    resize(400.0, 500.0);
  }

  void settle() {
    [view layoutSubtreeIfNeeded];
    macos_test::run_loop_for(0.03);
  }

  void resize(CGFloat width, CGFloat height) {
    [window setContentSize:NSMakeSize(width, height)];
    [view layoutSubtreeIfNeeded];
    [view.nvHost updateSurfaceWidth:static_cast<float>(width) height:static_cast<float>(height) scaleFactor:1.0f];
    settle();
  }

  NSScrollView *scroller(uint32_t node) {
    NSView *v = [view nativeViewForNodeId:node];
    CHECK([v isKindOfClass:[NSScrollView class]]);
    return (NSScrollView *)v;
  }

  NSPoint offset(uint32_t node) { return scroller(node).contentView.bounds.origin; }

  /// People scroll: AppKit moves the clip view and says so.
  void scroll(uint32_t node, CGFloat x, CGFloat y) {
    NSScrollView *sv = scroller(node);
    [sv.contentView scrollToPoint:NSMakePoint(x, y)];
    [sv reflectScrolledClipView:sv.contentView];
    settle();
  }
};

/// The app was told once that `node` is at `x`, `y`.
bool was_told_once(uint32_t node, float x, float y) {
  const std::vector<Told> &told = ScrollViewportApp::told[node];
  for (const Told &t : told) std::fprintf(stderr, "  told %u: %.1f, %.1f\n", node, static_cast<double>(t.x), static_cast<double>(t.y));
  return told.size() == 1u && std::abs(told[0].x - x) < 0.5f && std::abs(told[0].y - y) < 0.5f;
}

bool was_not_told(uint32_t node) { return ScrollViewportApp::told[node].empty(); }

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    Window w;
    auto &told = ScrollViewportApp::told;

    // People go to the end of three of them, and to the middle of one. Each is told once, from its own start.
    told.clear();
    w.scroll(kDown, 0.0, 1900.0);
    w.scroll(kAcross, 1600.0, 0.0);
    w.scroll(kAcrossRtl, 0.0, 0.0);
    w.scroll(kInTheMiddle, 0.0, 700.0);
    CHECK(was_told_once(kDown, 0.0f, 1900.0f));
    CHECK(was_told_once(kAcross, 1600.0f, 0.0f));
    CHECK(was_told_once(kAcrossRtl, -1600.0f, 0.0f));
    CHECK(was_told_once(kInTheMiddle, 0.0f, 700.0f));
    CHECK(near(w.offset(kAcrossRtlAtStart).x, 1600.0));

    // The window grows: the three at their end move back by what became visible, and the app hears of each move once.
    told.clear();
    w.resize(600.0, 1000.0);
    CHECK(near(w.offset(kDown).y, 1800.0) && was_told_once(kDown, 0.0f, 1800.0f));
    CHECK(near(w.offset(kAcross).x, 1400.0) && was_told_once(kAcross, 1400.0f, 0.0f));
    CHECK(near(w.offset(kAcrossRtl).x, 0.0) && was_told_once(kAcrossRtl, -1400.0f, 0.0f));
    CHECK(near(w.offset(kAcrossRtlAtStart).x, 1400.0) && was_not_told(kAcrossRtlAtStart));
    CHECK(near(w.offset(kInTheMiddle).y, 700.0) && was_not_told(kInTheMiddle));

    // It shrinks again: nothing has to move, so nobody is told.
    told.clear();
    w.resize(400.0, 500.0);
    for (const uint32_t node : {kDown, kAcross, kAcrossRtl, kAcrossRtlAtStart, kInTheMiddle}) CHECK(was_not_told(node));
    CHECK(near(w.offset(kDown).y, 1800.0) && near(w.offset(kAcross).x, 1400.0) && near(w.offset(kAcrossRtl).x, 200.0));
    CHECK(near(w.offset(kAcrossRtlAtStart).x, 1600.0) && near(w.offset(kInTheMiddle).y, 700.0));

    // People are still heard.
    w.scroll(kDown, 0.0, 300.0);
    CHECK(was_told_once(kDown, 0.0f, 300.0f));
    [w.view.nvHost teardownSession];
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "macos scroll viewport test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("macos scroll viewport test: ok\n");
  return 0;
}
