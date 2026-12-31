// macOS AppKit tests of which views a page keeps while it scrolls (`ScrollCullPlanner`), and where
// the views are that come back.
#include "SceneAdapter.h"

#import <nv/apple/scroll_cull.h>

#include <unordered_map>
#include <vector>

namespace {

using nv::host::testing::StickySceneFixture;

constexpr uint32_t kPage = 2u, kCard = 4u, kList = 5u, kNear = 6u, kFar = 7u, kPlain = 8u, kOuter = 9u, kInner = 10u,
                   kRow = 11u;

uint32_t id(uint32_t index) { return StickySceneFixture::nid(index); }

/// A page with a list in a card at the top, a card without a list, and a list in a list:
/// Root(1) -> Page(2) -> Content(3) -> Card(4) -> List(5) -> Near(6), Far(7)
///                                  -> Plain(8)
///                                  -> Outer(9) -> Inner(10) -> Row(11)
StickySceneFixture page_with_lists() {
  StickySceneFixture f(12u);
  const auto scrolls = [&f](uint32_t index) {
    f.set_scroll(index, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
    f.set_visual(index, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_SCROLL);
  };
  f.node(1u, 0u, {kPage}, {0, 0, 300, 200});
  f.node(kPage, 1u, {3u}, {0, 0, 300, 200});
  f.node(3u, kPage, {kCard, kPlain, kOuter}, {0, 0, 300, 3000});
  f.node(kCard, 3u, {kList}, {20, 40, 260, 120});
  f.node(kList, kCard, {kNear, kFar}, {30, 60, 240, 80});
  f.node(kNear, kList, {}, {30, 60, 240, 40});
  f.node(kFar, kList, {}, {30, 960, 240, 40});
  f.node(kPlain, 3u, {}, {20, 1000, 260, 100});
  f.node(kOuter, 3u, {kInner}, {20, 2000, 260, 160});
  f.node(kInner, kOuter, {kRow}, {30, 2010, 240, 100});
  f.node(kRow, kInner, {}, {30, 2010, 240, 40});
  for (const uint32_t index : {kPage, kList, kOuter, kInner}) scrolls(index);
  return f;
}

bool is_at(NSView *view, NSView *parent, CGFloat x, CGFloat y) {
  return view != nil && view.superview == parent && NSEqualPoints(view.frame.origin, NSMakePoint(x, y));
}

/// The page on the screen, and what people do with it.
struct Screen {
  StickySceneFixture f = page_with_lists();
  NvTestSceneAdapter *adapter = [[NvTestSceneAdapter alloc] initWithSize:NSMakeSize(300, 200)];
  NvAppleSceneReconciler *rec =
      [[NvAppleSceneReconciler alloc] initWithAdapter:adapter resources:^NSData *(uint32_t, uint64_t) { return nil; }];
  uint32_t frame = 0u;
  /// Where the list in the card is.
  float list = 0.0f;

  /// Shows a new frame of the page at an offset.
  void sync(float y) {
    f.scrolls.clear();
    f.add_scroll_offset(kPage, 0.0f, y);
    if (list != 0.0f) f.add_scroll_offset(kList, 0.0f, list);
    NvSceneView scene_view = f.view();
    scene_view.frame_id = ++frame;
    const auto scene = nv::host::SceneReader::open(&scene_view);
    CHECK(scene.has_value(), "the page opens");
    if (scene.has_value()) [rec syncFromScene:*scene];
  }

  /// Scrolls as a finger does it: no new frame, only another offset.
  void scroll(float y) {
    NvSceneView scene_view = f.view();
    if (const auto scene = nv::host::SceneReader::open(&scene_view)) {
      [rec updateScrollViewportForNodeId:id(kPage) offset:CGPointMake(0, y) scene:*scene];
    }
  }

  void go(float y, bool with_frame) { with_frame ? sync(y) : scroll(y); }

  NSView *view(uint32_t index) const { return [rec nativeViewForNodeId:id(index)]; }
  NSView *inside(uint32_t index) const { return ((NSScrollView *)view(index)).documentView; }

  bool only_the_page_is_on_the_window() const {
    NSView *page = view(kPage);
    for (NSView *child in rec.contentContainerView.subviews) {
      if (![page isDescendantOf:child]) return false;
    }
    return true;
  }
};

/// A list goes and comes with its card. Without the card, it would be on the window, above everything.
void test_a_list_goes_with_its_card() {
  Screen screen;
  const auto view = [&](uint32_t index) { return screen.view(index); };
  const auto inside = [&](uint32_t index) { return screen.inside(index); };
  const auto only_the_page_is_on_the_window = [&] { return screen.only_the_page_is_on_the_window(); };

  screen.sync(0.0f);
  CHECK(is_at(view(kList), view(kCard), 10, 20), "the list is in its card");
  CHECK(is_at(view(kNear), inside(kList), 0, 0) && view(kFar) == nil, "the list shows its first row");
  CHECK(view(kPlain) == nil && view(kOuter) == nil && view(kInner) == nil, "nothing is there for what is far below");

  for (const bool with_frame : {false, true}) {
    const auto go = [&](float y) { screen.go(y, with_frame); };
    go(1000.0f);
    CHECK(view(kCard) == nil && view(kPlain) != nil, "the card is gone, and another one is there");
    CHECK(view(kList).window == nil && view(kList).superview == nil, "the list is gone with its card");
    CHECK(only_the_page_is_on_the_window(), "nothing is above the page");
    screen.sync(1000.0f);
    CHECK(view(kList).superview == nil && only_the_page_is_on_the_window(), "a new frame does not bring the list back");

    go(2000.0f);
    CHECK(is_at(view(kInner), inside(kOuter), 10, 10), "a list in a list is there");
    CHECK(is_at(view(kRow), inside(kInner), 0, 0), "with its row");

    go(0.0f);
    CHECK(is_at(view(kList), view(kCard), 10, 20), "the list is in its card again");
    CHECK(is_at(view(kNear), inside(kList), 0, 0), "with its first row");
    CHECK(view(kInner).superview == nil && view(kOuter).superview == nil, "both lists below are gone");
    CHECK(only_the_page_is_on_the_window(), "nothing is above the page");
  }
}

/// A list stays while people type in it, with all that is around it. Without its view, the text field would lose the
/// focus, and the keyboard would close.
void test_a_list_stays_while_people_type_in_it() {
  for (const bool with_frame : {false, true}) {
    Screen screen;
    screen.sync(0.0f);
    NSView *field = screen.view(kNear);
    screen.rec.focusedNodeId = id(kNear);
    screen.go(1000.0f, with_frame);
    CHECK(field != nil && screen.view(kNear) == field, "the field still has its view");
    CHECK(is_at(field, screen.inside(kList), 0, 0), "it is in its list");
    CHECK(is_at(screen.view(kList), screen.view(kCard), 10, 20), "the list is in its card");
    CHECK(is_at(screen.view(kCard), screen.view(3u), 20, 40), "the card is on the page");
    CHECK(screen.view(kFar) == nil, "the rows of the list that nobody sees are not there");
    CHECK(screen.view(kPlain) != nil, "what people scroll to is there");

    screen.rec.focusedNodeId = 0u;
    screen.go(2000.0f, with_frame);
    CHECK(screen.view(kCard) == nil && screen.view(kList).superview == nil, "without the focus, the list goes");
    CHECK(screen.only_the_page_is_on_the_window(), "nothing is above the page");

    NSView *row = screen.view(kRow);
    screen.rec.focusedNodeId = id(kRow);
    screen.go(0.0f, with_frame);
    CHECK(row != nil && is_at(row, screen.inside(kInner), 0, 0), "a list in a list stays with its field");
    CHECK(is_at(screen.view(kInner), screen.inside(kOuter), 10, 10), "and so does the list around it");
    CHECK(is_at(screen.view(kNear), screen.inside(kList), 0, 0), "the first list is back");
  }
}

/// A hidden view that starts to stick or to move has to be looked at again.
void test_what_a_hidden_view_becomes_is_not_missed() {
  struct MockHandle {
    bool culled = true;
    bool has_applied_scroll = false;
    float last_applied_scroll_x = 0.0f, last_applied_scroll_y = 0.0f;
  };
  struct MockTree {
    std::unordered_map<uint32_t, MockHandle> m;
    MockHandle *find(uint32_t id) { auto it = m.find(id); return it != m.end() ? &it->second : nullptr; }
  } mockTree;
  StickySceneFixture cf(6u);
  cf.node(1u, 0u, {2u}, {0, 0, 200, 200});
  cf.node(2u, 1u, {3u}, {0, 0, 200, 200});
  cf.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  cf.node(3u, 2u, {}, {0, 1200, 100, 40});
  mockTree.m[StickySceneFixture::nid(2u)] = MockHandle{false, false, 0.0f, 0.0f};
  mockTree.m[StickySceneFixture::nid(3u)] = MockHandle{true, false, 0.0f, 0.0f};
  nv::apple::ScrollCullPlanner cull;
  nv::apple::ScrollViewportBand band{};
  band.scroll_index = 2u;
  band.viewport_w = 200.0f;
  band.viewport_h = 200.0f;
  cull.bands[StickySceneFixture::nid(2u)] = band;
  cull.cull_mask.assign(6u, 0u);
  cull.cull_mask[3u] = 1u;

  cf.dirty = {3u};
  {
    NvSceneView v0 = cf.view();
    auto s0 = nv::host::SceneReader::open(&v0);
    nv::host::SceneTables t0; t0.bind(*s0);
    CHECK(nv::apple::can_skip_cull_sync(cull, *s0, &t0, &mockTree, true, false),
          "plain dirty culled child still allows skipping cull sync");
  }
  cf.set_layout(3u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
  {
    NvSceneView v1 = cf.view();
    auto s1 = nv::host::SceneReader::open(&v1);
    nv::host::SceneTables t1; t1.bind(*s1);
    CHECK(!nv::apple::can_skip_cull_sync(cull, *s1, &t1, &mockTree, true, false),
          "culled node gaining position:sticky invalidates can_skip_cull_sync");
  }
  cf.set_layout(3u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STATIC);
  cf.set_transform_f32(3u, NV_TABLE_TRANSFORM_TRANSLATE_X, 8.0f);
  {
    NvSceneView v2 = cf.view();
    auto s2 = nv::host::SceneReader::open(&v2);
    nv::host::SceneTables t2; t2.bind(*s2);
    CHECK(!nv::apple::can_skip_cull_sync(cull, *s2, &t2, &mockTree, true, false),
          "culled node gaining nv.transform invalidates can_skip_cull_sync");
  }
}

/// People come back to a page where they left it, and so are the lists in it. While it is hidden, nothing in it has a
/// size. Views that took over that size would scroll to their start.
void test_a_page_is_where_it_was_after_it_was_hidden() {
  constexpr float kPlace = 60.0f, kListPlace = 500.0f;
  for (const bool is_shorter : {false, true}) {
    Screen screen;
    screen.list = kListPlace;
    screen.sync(kPlace);
    const auto scroller = [&](uint32_t index) { return (NSScrollView *)screen.view(index); };
    const auto at = [&](uint32_t index) { return scroller(index).contentView.bounds.origin.y; };
    const auto height = [&](uint32_t index) { return scroller(index).documentView.frame.size.height; };
    NSScrollView *page = scroller(kPage), *list = scroller(kList);
    CHECK(at(kPage) == kPlace && at(kList) == kListPlace, "both are where people scrolled them to");
    const auto rects = screen.f.rects;
    const auto show = [&](bool is_shown) {
      screen.f.facts.box_kinds[kPage] = is_shown ? NV_BOX_KIND_BOX : NV_BOX_KIND_NONE;
      screen.f.rects = rects;
      if (!is_shown) std::fill(screen.f.rects.begin() + kPage, screen.f.rects.end(), NvLayoutRect{});
    };
    for (int times = 0; times < 2; ++times) {
      show(false);
      screen.sync(kPlace);
      screen.sync(kPlace);
      CHECK(page.hidden && page.frame.size.height == 0.0, "the page is hidden, and has no size");
      CHECK(at(kPage) == kPlace && at(kList) == kListPlace, "nothing scrolls meanwhile");
      CHECK(height(kPage) == 3000.0 && height(kList) == 940.0, "there is as much in them as before");
      show(true);
      if (is_shorter) {
        screen.f.rects[kFar].y = 360.0f;
        screen.list = 260.0f;
      }
      screen.sync(kPlace);
      CHECK(!page.hidden && scroller(kPage) == page && scroller(kList) == list, "both are back");
      CHECK(at(kPage) == kPlace, "the page is where it was");
      CHECK(at(kList) == (is_shorter ? 260.0 : kListPlace), "and so is the list, or at its end if that is nearer now");
      CHECK(height(kList) == (is_shorter ? 340.0 : 940.0), "it knows what is in it");
      if (is_shorter) break;
    }
  }
}

/// A list that people see and that has nothing in it any more. It is empty, not hidden.
void test_an_empty_list_has_nothing_to_scroll() {
  Screen screen;
  screen.sync(0.0f);
  NSScrollView *list = (NSScrollView *)screen.view(kList);
  CHECK(list.documentView.frame.size.height == 940.0, "there is something in it");
  screen.f.rects[kList].width = screen.f.rects[kList].height = 0.0f;
  screen.f.rects[kNear] = screen.f.rects[kFar] = screen.f.rects[kList];
  screen.sync(0.0f);
  CHECK(!list.hidden && list.documentView.frame.size.height == 0.0, "and now there is not");
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_a_list_goes_with_its_card();
    test_a_list_stays_while_people_type_in_it();
    test_what_a_hidden_view_becomes_is_not_missed();
    test_a_page_is_where_it_was_after_it_was_hidden();
    test_an_empty_list_has_nothing_to_scroll();
  }
  return finish_checks("nv_apple_scroll_cull_test");
}
