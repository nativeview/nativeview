// macOS hit-testing over the real `libnv_runtime` (CSS semantics):
// - a `display: contents` wrapper around the whole app (as `ShortcutProvider`) gets no `NSView`, so
//   no 0x0 view swallows the UI: `-hitTest:` lands on the pressable view and a synthetic click
//   through `-[NSWindow sendEvent:]` on an inactive window reaches the press path; a label keeps
//   passing hits to its button after AppKit attaches its own recognizer to it;
// - toggling the wrapper to a box and back reparents the views without breaking hit-testing;
// - a child overflowing an `overflow: visible` parent stays hittable, the parent's own box still
//   hits the parent, and the same child under `overflow: hidden` is clipped from hit-testing.
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

#import <nv/apple/component_host.h>
#import <nv/apple/offscreen_capture.h>
#import <nv/macos_shell/component_view.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/nv02_writer.hpp>

#include <cstdio>
#include <cstdlib>
#include <string>
#include <string_view>
#include <vector>

static int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

/// Records the presses the native click recognizers hand to the runtime.
@interface NvRecordingMacView : RCTNvMacComponentView
@property (nonatomic) std::vector<uint32_t> presses;
@end

@implementation NvRecordingMacView
- (void)simulatePressOnNodeId:(uint32_t)nodeId atPoint:(CGPoint)point {
  _presses.push_back(nodeId);
  [super simulatePressOnNodeId:nodeId atPoint:point];
}
@end

namespace {

using nv::host::length_points;
using nv::host::Nv02Writer;

// ROOT(1) -> wrapper(2, display: contents) -> [panel(3) 200x100 padding 10 -> button(4) 80x30
// pressable -> label(5) "Go"; parent(6) 50x50 -> child(7) 40x40 margin-left 60, pressable].
constexpr uint32_t kRoot = 1u, kWrapper = 2u, kPanel = 3u, kButton = 4u, kLabel = 5u, kParent = 6u, kChild = 7u;

void size(Nv02Writer &w, uint32_t node, float width, float height) {
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(width)));
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(height)));
}

void pressable(Nv02Writer &w, uint32_t node) {
  CHECK(w.set_events(node, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
                     NV_INTERACTION_EVENT_SET_PRESS));
}

bool submit(NvAppleComponentHost *host, Nv02Writer &w, uint64_t &frame) {
  const std::span<const uint8_t> bytes = w.finish(++frame);
  return [host submitNv02Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]];
}

/// `-hitTest:` of the window's content at `p` (root-view coordinates).
NSView *hit(NSView *root, NSPoint p) { return [root hitTest:[root convertPoint:p toView:root.superview]]; }

/// A left click at `p` (root-view coordinates) delivered through `-[NSWindow sendEvent:]`.
void click(NSWindow *window, NSView *root, NSPoint p) {
  const NSPoint at = [root convertPoint:p toView:nil];
  for (const NSEventType type : {NSEventTypeLeftMouseDown, NSEventTypeLeftMouseUp}) {
    NSEvent *e = [NSEvent mouseEventWithType:type location:at modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
                                windowNumber:window.windowNumber context:nil eventNumber:0 clickCount:1
                                    pressure:type == NSEventTypeLeftMouseDown ? 1.0f : 0.0f];
    [window sendEvent:e];
  }
}

/// No node view anywhere under `view` has an empty frame while it has subviews (the old 0x0
/// `display: contents` wrapper that clipped every hit away).
bool no_empty_wrappers(NSView *view) {
  for (NSView *sub in view.subviews) {
    if (sub.subviews.count > 0u && NSIsEmptyRect(sub.frame) && ![sub isKindOfClass:[NSScrollView class]]) return false;
    if (!no_empty_wrappers(sub)) return false;
  }
  return true;
}

void test_contents_wrapper_and_overflow_hit_testing() {
  NvRecordingMacView *root = [[NvRecordingMacView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
  NvAppleComponentHost *host = root.nvHost;
  CHECK(host != nil);
  if (host == nil) return;
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                 styleMask:NSWindowStyleMaskBorderless
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  window.releasedWhenClosed = NO;
  window.contentView = root;
  [window setFrameOrigin:NSMakePoint(-20000, -20000)];  // on screen for event delivery, out of sight
  [window orderFrontRegardless];
  [host updateSurfaceWidth:400.0f height:300.0f scaleFactor:2.0f];

  Nv02Writer w;
  uint64_t frame = 0u;
  for (uint32_t id = kRoot; id <= kChild; ++id) w.create(id);
  w.set_children(kRoot, std::vector<uint32_t>{kWrapper});
  w.set_children(kWrapper, std::vector<uint32_t>{kPanel, kParent});
  w.set_children(kPanel, std::vector<uint32_t>{kButton});
  w.set_children(kButton, std::vector<uint32_t>{kLabel});
  w.set_children(kParent, std::vector<uint32_t>{kChild});
  CHECK(w.set(kWrapper, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_CONTENTS));
  size(w, kPanel, 200.0f, 100.0f);
  for (const NvFieldSpec f : {NV_TABLE_LAYOUT_PADDING_LEFT, NV_TABLE_LAYOUT_PADDING_TOP}) {
    CHECK(w.set(kPanel, NV_TABLE_LAYOUT_DESC, f, length_points(10.0f)));
  }
  size(w, kButton, 80.0f, 30.0f);
  pressable(w, kButton);
  CHECK(w.set_str(kLabel, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Go"));
  size(w, kParent, 50.0f, 50.0f);
  size(w, kChild, 40.0f, 40.0f);
  CHECK(w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_MARGIN_LEFT, length_points(60.0f)));
  pressable(w, kChild);
  CHECK(submit(host, w, frame));

  NSView *panel = [root nativeViewForNodeId:kPanel];
  NSView *button = [root nativeViewForNodeId:kButton];
  NSView *parent = [root nativeViewForNodeId:kParent];
  NSView *child = [root nativeViewForNodeId:kChild];
  CHECK([root nativeViewForNodeId:kWrapper] == nil);  // contents: no view of its own
  // Root-level views live in the host's content container (top layers sit beside it).
  NSView *content = panel.superview;
  CHECK(content != nil && content.superview == root && [host nodeIdForNativeView:content] == 0u);
  CHECK(parent.superview == content && button.superview == panel);
  CHECK(NSEqualRects(button.frame, NSMakeRect(10, 10, 80, 30)));
  CHECK(NSEqualRects(parent.frame, NSMakeRect(0, 100, 50, 50)) && NSEqualRects(child.frame, NSMakeRect(60, 0, 40, 40)));
  CHECK(no_empty_wrappers(root));

  // The whole UI under the wrapper is hittable, and a real click on an inactive window presses.
  CHECK(hit(root, NSMakePoint(50, 25)) == button);  // the label passes clicks to its button
  CHECK(!window.isKeyWindow && [button acceptsFirstMouse:nil]);
  click(window, root, NSMakePoint(50, 25));
  CHECK(root.presses == std::vector<uint32_t>{kButton});
  // AppKit attaches recognizers of its own to controls (`NSControlGestureRecognizer` on a label
  // in a live window): the label must still pass hits through to its button.
  [[root nativeViewForNodeId:kLabel] addGestureRecognizer:[[NSPressGestureRecognizer alloc] init]];
  CHECK(hit(root, NSMakePoint(50, 25)) == button);

  // Overflow: the child sticks out of its `overflow: visible` parent and stays hittable.
  CHECK(hit(root, NSMakePoint(80, 120)) == child);
  CHECK(hit(root, NSMakePoint(25, 125)) == parent);  // the parent's own box
  CHECK([host nodeIdForNativeView:hit(root, NSMakePoint(300, 250))] == 0u);  // empty space: no node view
  click(window, root, NSMakePoint(80, 120));
  CHECK(root.presses == (std::vector<uint32_t>{kButton, kChild}));

  // `overflow: hidden` clips the child from both painting and hit-testing.
  CHECK(w.set(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN));
  CHECK(w.set(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN));
  CHECK(submit(host, w, frame));
  CHECK(parent.layer.masksToBounds);
  CHECK([host nodeIdForNativeView:hit(root, NSMakePoint(80, 120))] == 0u);
  CHECK(hit(root, NSMakePoint(25, 125)) == parent);
  click(window, root, NSMakePoint(80, 120));
  CHECK(root.presses.size() == 2u);

  // A radius alone does not clip (CSS): back to `visible` with a rounded parent.
  CHECK(w.set(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_VISIBLE));
  CHECK(w.set(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_VISIBLE));
  CHECK(w.set_f32(kParent, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 8.0f));
  CHECK(submit(host, w, frame));
  CHECK(!parent.layer.masksToBounds && parent.layer.cornerRadius == 8.0);
  CHECK(hit(root, NSMakePoint(80, 120)) == child);

  // The wrapper gains a box (a view holding panel and parent), then loses it again.
  CHECK(w.set(kWrapper, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX));
  size(w, kWrapper, 400.0f, 300.0f);
  CHECK(submit(host, w, frame));
  NSView *wrapper = [root nativeViewForNodeId:kWrapper];
  CHECK(wrapper != nil && wrapper.superview == content && panel.superview == wrapper && parent.superview == wrapper);
  CHECK(hit(root, NSMakePoint(50, 25)) == button && hit(root, NSMakePoint(80, 120)) == child);
  CHECK(w.set(kWrapper, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_CONTENTS));
  CHECK(submit(host, w, frame));
  CHECK([root nativeViewForNodeId:kWrapper] == nil && wrapper.superview == nil);
  CHECK(panel.superview == content && parent.superview == content && no_empty_wrappers(root));
  click(window, root, NSMakePoint(50, 25));
  CHECK(root.presses == (std::vector<uint32_t>{kButton, kChild, kButton}));
  [window close];
}

void set_outset(Nv02Writer &w, uint32_t node, uint8_t top, uint8_t right, uint8_t bottom, uint8_t left) {
  CHECK(w.set(node, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_TOP, top));
  CHECK(w.set(node, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_RIGHT, right));
  CHECK(w.set(node, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_BOTTOM, bottom));
  CHECK(w.set(node, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_LEFT, left));
}

void place_abs(Nv02Writer &w, uint32_t node, float x, float y, float width, float height) {
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE));
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, length_points(x)));
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, length_points(y)));
  size(w, node, width, height);
}

void test_hit_outset_priority_and_clipping() {
  NvRecordingMacView *root = [[NvRecordingMacView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
  NvAppleComponentHost *host = root.nvHost;
  CHECK(host != nil);
  if (host == nil) return;
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                 styleMask:NSWindowStyleMaskBorderless
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  window.releasedWhenClosed = NO;
  window.contentView = root;
  [window setFrameOrigin:NSMakePoint(-20000, -20000)];
  [window orderFrontRegardless];
  [host updateSurfaceWidth:400.0f height:300.0f scaleFactor:2.0f];

  constexpr uint32_t kCard = 2u, kSib = 3u, kBtn = 4u, kClip = 5u, kClippedBtn = 6u;
  Nv02Writer w;
  uint64_t frame = 0u;
  for (uint32_t id = kRoot; id <= kClippedBtn; ++id) w.create(id);
  place_abs(w, kCard, 20.0f, 20.0f, 200.0f, 120.0f);
  place_abs(w, kSib, 40.0f, 40.0f, 16.0f, 16.0f);
  pressable(w, kSib);
  place_abs(w, kBtn, 60.0f, 40.0f, 16.0f, 16.0f);
  pressable(w, kBtn);
  set_outset(w, kBtn, 12u, 12u, 12u, 12u);
  place_abs(w, kClip, 240.0f, 20.0f, 40.0f, 40.0f);
  CHECK(w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN));
  CHECK(w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN));
  place_abs(w, kClippedBtn, 0.0f, 0.0f, 12.0f, 12.0f);
  pressable(w, kClippedBtn);
  set_outset(w, kClippedBtn, 10u, 10u, 10u, 10u);
  w.set_children(kRoot, std::vector<uint32_t>{kCard, kClip});
  w.set_children(kCard, std::vector<uint32_t>{kSib, kBtn});
  w.set_children(kClip, std::vector<uint32_t>{kClippedBtn});
  CHECK(submit(host, w, frame));

  NSView *card = [root nativeViewForNodeId:kCard];
  NSView *sib = [root nativeViewForNodeId:kSib];
  NSView *btn = [root nativeViewForNodeId:kBtn];
  NSView *clippedBtn = [root nativeViewForNodeId:kClippedBtn];
  // Card at (20,20): sib at (60..76, 60..76), btn at (80..96, 60..76) with 12px ring (68..108, 48..88).
  CHECK(hit(root, NSMakePoint(104, 68)) == btn);   // inside btn's right outset ring
  CHECK(hit(root, NSMakePoint(78, 68)) == btn);    // gap between sib and btn: ring wins over card
  CHECK(hit(root, NSMakePoint(72, 68)) == sib);    // overlap with sib's real box: sib wins even though btn paints above
  CHECK(hit(root, NSMakePoint(110, 68)) == card);  // past btn's outset ring: card wins
  // Clipping ancestor cuts off clippedBtn's outset past (240, 20).
  CHECK(hit(root, NSMakePoint(258, 26)) == clippedBtn);
  CHECK([host nodeIdForNativeView:hit(root, NSMakePoint(235, 26))] == 0u);
  [window close];
}

void test_live_kitchen_sink_hit_outset() {
  const char *dylib = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
  if (dylib == nullptr || *dylib == '\0') return;
  const NSRect frame = NSMakeRect(0, 0, 1100, 3600);
  RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:frame];
  NSWindow *window = [[NSWindow alloc] initWithContentRect:frame
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  window.contentView = view;
  [window orderFrontRegardless];
  NSError *err = nil;
  CHECK([view loadNvDylibAtPath:@(dylib) surfaceId:1u error:&err]);
  CHECK([view applyPropsDictionary:@{@"section" : @"overlays"}]);
  NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:view];
  auto pump = [&](NSTimeInterval s) {
    const int steps = std::max(1, static_cast<int>(s / 0.02));
    for (int i = 0; i < steps; ++i) {
      [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:s / steps]];
      [host renderFrame];
    }
  };
  auto node_by_test_id = [&](std::string_view tid) -> uint32_t {
    __block uint32_t out = 0u;
    [host withSceneReader:^(const nv::host::SceneReader &scene) {
      nv::host::BoundTable dbg;
      dbg.bind(scene, NV_TABLE_DEBUG_ID_DESC);
      for (uint32_t i = 1u; i < scene.node_capacity(); ++i) {
        if (!scene.is_live(i)) continue;
        const nv::host::RowRef r = dbg.at(i);
        if (r.present() && r.str(NV_TABLE_DEBUG_ID_TEST_ID, scene) == tid) {
          out = nv::host::make_node_id(i, scene.row(i)->generation);
          return;
        }
      }
    }];
    return out;
  };
  auto text_by_test_id = [&](std::string_view tid) -> std::string {
    __block std::string out;
    [host withSceneReader:^(const nv::host::SceneReader &scene) {
      nv::host::BoundTable dbg, txt;
      dbg.bind(scene, NV_TABLE_DEBUG_ID_DESC);
      txt.bind(scene, NV_TABLE_TEXT_DESC);
      for (uint32_t i = 1u; i < scene.node_capacity(); ++i) {
        if (!scene.is_live(i)) continue;
        const nv::host::RowRef dr = dbg.at(i);
        if (!dr.present() || dr.str(NV_TABLE_DEBUG_ID_TEST_ID, scene) != tid) continue;
        const nv::host::RowRef tr = txt.at(i);
        if (tr.present()) out = std::string(tr.str(NV_TABLE_TEXT_TEXT, scene));
        return;
      }
    }];
    return out;
  };
  auto send_click = [&](NSPoint rootPt) {
    const NSPoint winPt = [view convertPoint:rootPt toView:nil];
    NSEvent *down = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown
                                       location:winPt
                                  modifierFlags:0
                                      timestamp:1.0
                                   windowNumber:window.windowNumber
                                        context:nil
                                    eventNumber:1
                                     clickCount:1
                                       pressure:1.0f];
    NSEvent *up = [NSEvent mouseEventWithType:NSEventTypeLeftMouseUp
                                     location:winPt
                                modifierFlags:0
                                    timestamp:1.02
                                 windowNumber:window.windowNumber
                                      context:nil
                                  eventNumber:2
                                   clickCount:1
                                     pressure:0.0f];
    [window sendEvent:down];
    [window sendEvent:up];
    pump(0.05);
  };

  for (int i = 0; i < 60 && node_by_test_id("ks-hit-outset") == 0u; ++i) pump(0.05);
  const uint32_t plain_id = node_by_test_id("ks-hit-plain");
  const uint32_t outset_id = node_by_test_id("ks-hit-outset");
  CHECK(plain_id != 0u && outset_id != 0u);
  if (plain_id == 0u || outset_id == 0u) {
    [window close];
    return;
  }
  NSView *plain_v = [view nativeViewForNodeId:plain_id];
  NSView *outset_v = [view nativeViewForNodeId:outset_id];
  CHECK(plain_v != nil && outset_v != nil);
  const NSRect pr = [plain_v convertRect:plain_v.bounds toView:view];
  const NSRect or_ = [outset_v convertRect:outset_v.bounds toView:view];
  CHECK(std::abs(pr.size.width - or_.size.width) <= 1.0 && std::abs(pr.size.height - or_.size.height) <= 1.0);

  const NSPoint plain_miss = NSMakePoint(pr.origin.x - 8.0, NSMidY(pr));
  const NSPoint outset_hit = NSMakePoint(or_.origin.x - 8.0, NSMidY(or_));
  const NSPoint outset_miss = NSMakePoint(or_.origin.x - 16.0, NSMidY(or_));
  CHECK(hit(view, plain_miss) != plain_v);
  CHECK(hit(view, outset_hit) == outset_v);
  CHECK(hit(view, outset_miss) != outset_v);

  send_click(plain_miss);
  CHECK(text_by_test_id("ks-hit-plain-count") == "Presses: 0");
  send_click(outset_hit);
  CHECK(text_by_test_id("ks-hit-outset-count") == "Presses: 1");
  send_click(outset_miss);
  CHECK(text_by_test_id("ks-hit-outset-count") == "Presses: 1");

  // Toggle visual ring ON and optionally capture a PNG of the HitAreaCard for visual inspection.
  const uint32_t ring_sw = node_by_test_id("ks-hit-rings");
  const uint32_t card_id = node_by_test_id("ks-hit-area-card");
  if (ring_sw != 0u) {
    NSView *sw_v = [view nativeViewForNodeId:ring_sw];
    if (sw_v != nil) {
      const NSRect sr = [sw_v convertRect:sw_v.bounds toView:view];
      send_click(NSMakePoint(NSMidX(sr), NSMidY(sr)));
      pump(0.1);
    }
  }
  const char *shots_dir = std::getenv("NV_SHOTS_DIR");
  if (shots_dir != nullptr && *shots_dir != '\0' && card_id != 0u) {
    NSView *card_v = [view nativeViewForNodeId:card_id];
    if (card_v != nil) {
      const NSRect cb = card_v.bounds;
      NSBitmapImageRep *rep = [card_v bitmapImageRepForCachingDisplayInRect:cb];
      [card_v cacheDisplayInRect:cb toBitmapImageRep:rep];
      NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
      [png writeToFile:[NSString stringWithFormat:@"%s/appkit-hit-area-card.png", shots_dir] atomically:YES];
    }
  }
  [window close];
}

void test_live_kitchen_sink_3d_card_flip() {
  const char *dylib = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
  if (dylib == nullptr || *dylib == '\0') return;
  const NSRect frame = NSMakeRect(0, 0, 1100, 2600);
  RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:frame];
  NSWindow *window = [[NSWindow alloc] initWithContentRect:frame
                                                 styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  window.contentView = view;
  [window orderFrontRegardless];
  NSError *err = nil;
  CHECK([view loadNvDylibAtPath:@(dylib) surfaceId:2u error:&err]);
  CHECK([view applyPropsDictionary:@{@"section" : @"motion"}]);
  NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:view];
  auto pump = [&](NSTimeInterval s) {
    const int steps = std::max(1, static_cast<int>(s / 0.02));
    for (int i = 0; i < steps; ++i) {
      [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:s / steps]];
      [host renderFrame];
    }
  };
  auto node_by_test_id = [&](std::string_view tid) -> uint32_t {
    __block uint32_t out = 0u;
    [host withSceneReader:^(const nv::host::SceneReader &scene) {
      nv::host::BoundTable dbg;
      dbg.bind(scene, NV_TABLE_DEBUG_ID_DESC);
      for (uint32_t i = 1u; i < scene.node_capacity(); ++i) {
        if (!scene.is_live(i)) continue;
        const nv::host::RowRef r = dbg.at(i);
        if (r.present() && r.str(NV_TABLE_DEBUG_ID_TEST_ID, scene) == tid) {
          out = nv::host::make_node_id(i, scene.row(i)->generation);
          return;
        }
      }
    }];
    return out;
  };
  auto text_by_test_id = [&](std::string_view tid) -> std::string {
    __block std::string out;
    [host withSceneReader:^(const nv::host::SceneReader &scene) {
      nv::host::BoundTable dbg, txt;
      dbg.bind(scene, NV_TABLE_DEBUG_ID_DESC);
      txt.bind(scene, NV_TABLE_TEXT_DESC);
      for (uint32_t i = 1u; i < scene.node_capacity(); ++i) {
        if (!scene.is_live(i)) continue;
        const nv::host::RowRef dr = dbg.at(i);
        if (!dr.present() || dr.str(NV_TABLE_DEBUG_ID_TEST_ID, scene) != tid) continue;
        const nv::host::RowRef tr = txt.at(i);
        if (tr.present()) out = std::string(tr.str(NV_TABLE_TEXT_TEXT, scene));
        return;
      }
    }];
    return out;
  };
  auto click_node = [&](uint32_t nid) {
    NSView *nv = [view nativeViewForNodeId:nid];
    CHECK(nv != nil);
    if (nv == nil) return;
    const NSRect r = [nv convertRect:nv.bounds toView:view];
    click(window, view, NSMakePoint(NSMidX(r), NSMidY(r)));
    pump(0.1);
  };

  for (int i = 0; i < 60 && node_by_test_id("ks-3d-flip-stage") == 0u; ++i) pump(0.05);
  const uint32_t card_section = node_by_test_id("ks-3d-transforms-card");
  const uint32_t stage_id = node_by_test_id("ks-3d-flip-stage");
  const uint32_t front_face = node_by_test_id("ks-3d-front-face");
  const uint32_t back_face = node_by_test_id("ks-3d-back-face");
  const uint32_t front_btn = node_by_test_id("ks-3d-front-action");
  const uint32_t back_btn = node_by_test_id("ks-3d-back-action");
  const uint32_t btn_45 = node_by_test_id("ks-3d-angle-45");
  const uint32_t btn_180 = node_by_test_id("ks-3d-angle-180");
  CHECK(stage_id != 0u && front_face != 0u && back_face != 0u && front_btn != 0u && back_btn != 0u);
  if (stage_id == 0u || front_btn == 0u || back_btn == 0u) {
    [window close];
    return;
  }

  NSView *stage_v = [view nativeViewForNodeId:stage_id];
  NSView *front_v = [view nativeViewForNodeId:front_face];
  NSView *back_v = [view nativeViewForNodeId:back_face];
  CHECK(stage_v.layer != nil && std::abs(stage_v.layer.sublayerTransform.m34 + (1.0 / 900.0)) < 1e-4);
  CHECK(front_v.layer != nil && !front_v.layer.doubleSided);
  CHECK(back_v.layer != nil && !back_v.layer.doubleSided);

  const char *shots_dir = std::getenv("NV_SHOTS_DIR");
  auto dump_card = [&](const char *name) {
    if (shots_dir == nullptr || *shots_dir == '\0' || card_section == 0u) return;
    NSView *cv = [view nativeViewForNodeId:card_section];
    if (cv == nil) return;
    std::string err_str;
    const std::string path = std::string(shots_dir) + "/" + name + ".png";
    CHECK(nv::apple::capture_view_to_png(cv, static_cast<int>(cv.bounds.size.width),
                                         static_cast<int>(cv.bounds.size.height), 1.0f, path, &err_str));
  };

  // 0deg: clicking Front Action increments Front clicks.
  click_node(front_btn);
  CHECK(text_by_test_id("ks-3d-hit-readout").find("Front clicks: 1") != std::string::npos);
  dump_card("appkit_0deg");

  // 45deg: mid-flip foreshortened render via CARenderer (wait past 420ms transition).
  click_node(btn_45);
  pump(0.65);
  dump_card("appkit_45deg");

  // 180deg: Front face backface-culled so clicking at Back Action coordinates reaches Back Action!
  click_node(btn_180);
  pump(0.65);
  dump_card("appkit_180deg");

  NSView *back_btn_v = [view nativeViewForNodeId:back_btn];
  CHECK(back_btn_v != nil);
  if (back_btn_v != nil) {
    const NSRect br = [back_btn_v convertRect:back_btn_v.bounds toView:view];
    click(window, view, NSMakePoint(NSMidX(br), NSMidY(br)));
    pump(0.15);
  }
  const std::string readout = text_by_test_id("ks-3d-hit-readout");
  CHECK(readout.find("Front clicks: 1") != std::string::npos &&
        readout.find("Back clicks: 1") != std::string::npos);
  if (readout.find("Back clicks: 1") == std::string::npos) {
    std::fprintf(stderr, "macos_hit_test_test: unexpected 3D readout: %s\n", readout.c_str());
  }
  [window close];
}

void test_transformed_native_hit_testing_and_cross_parent_z_index() {
  NvRecordingMacView *root = [[NvRecordingMacView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
  NvAppleComponentHost *host = root.nvHost;
  CHECK(host != nil);
  if (host == nil) return;
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300) styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
  window.releasedWhenClosed = NO; window.contentView = root;
  [window setFrameOrigin:NSMakePoint(-20000, -20000)]; [window orderFrontRegardless];
  [host updateSurfaceWidth:400.0f height:300.0f scaleFactor:2.0f];

  // 1. Native NSButton inside a transformed ancestor: AppKit `-hitTest:` follows `CALayer.transform`.
  constexpr uint32_t kStage = 2u, kControlHost = 3u, kTabBar = 4u, kTab0 = 5u, kLabel0 = 6u,
                     kTab1 = 7u, kPill = 8u, kLabel1 = 9u, kScWrap = 10u, kTrapped = 11u,
                     kScroll = 12u, kSection = 13u, kStickyHdr = 14u;
  Nv02Writer w; uint64_t frame = 0u;
  for (uint32_t id = kRoot; id <= kStickyHdr; ++id) w.create(id);
  place_abs(w, kStage, 20.0f, 20.0f, 80.0f, 40.0f);
  CHECK(w.set_f32(kStage, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 100.0f));
  CHECK(w.set_f32(kStage, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 90.0f));
  place_abs(w, kControlHost, 10.0f, 5.0f, 60.0f, 30.0f); pressable(w, kControlHost);

  // 2. Cross-parent `z_index`: TabBar (isolated SC) -> [Tab0 -> Label0 (z=1), Tab1 -> [Pill (z=0, tx=-100), Label1 (z=1)]].
  place_abs(w, kTabBar, 20.0f, 160.0f, 200.0f, 40.0f);
  CHECK(w.set(kTabBar, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE));
  place_abs(w, kTab0, 0.0f, 0.0f, 100.0f, 40.0f);
  place_abs(w, kLabel0, 10.0f, 5.0f, 80.0f, 30.0f);
  CHECK(w.set(kLabel0, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 1u)); pressable(w, kLabel0);
  place_abs(w, kTab1, 100.0f, 0.0f, 100.0f, 40.0f);
  place_abs(w, kPill, 0.0f, 0.0f, 100.0f, 40.0f);
  CHECK(w.set_f32(kPill, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, -100.0f)); pressable(w, kPill);
  place_abs(w, kLabel1, 10.0f, 5.0f, 80.0f, 30.0f);
  CHECK(w.set(kLabel1, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 1u)); pressable(w, kLabel1);

  // 3. Real stacking context (`opacity: 0.5`) traps `kTrapped` (`z_index: 5`) inside `kScWrap`.
  place_abs(w, kScWrap, 240.0f, 160.0f, 80.0f, 40.0f);
  CHECK(w.set_f32(kScWrap, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.5f));
  place_abs(w, kTrapped, 10.0f, 5.0f, 60.0f, 30.0f);
  CHECK(w.set(kTrapped, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 5u));

  // 4. Sticky header with `z_index: 1` promoted into its enclosing scroll container keeps host-relative frame on scroll.
  place_abs(w, kScroll, 20.0f, 210.0f, 120.0f, 80.0f); w.attach(kScroll, NV_TABLE_SCROLL_DESC);
  CHECK(w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL));
  place_abs(w, kSection, 0.0f, 30.0f, 120.0f, 300.0f);
  CHECK(w.set(kStickyHdr, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, length_points(100.0f))); CHECK(w.set(kStickyHdr, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, length_points(24.0f)));
  CHECK(w.set(kStickyHdr, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_MARGIN_LEFT, length_points(10.0f))); CHECK(w.set(kStickyHdr, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_MARGIN_TOP, length_points(10.0f)));
  CHECK(w.set(kStickyHdr, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY));
  CHECK(w.set(kStickyHdr, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, length_points(0.0f)));
  CHECK(w.set(kStickyHdr, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 1u));

  w.set_children(kRoot, std::vector<uint32_t>{kStage, kTabBar, kScWrap, kScroll});
  w.set_children(kStage, std::vector<uint32_t>{kControlHost});
  w.set_children(kTabBar, std::vector<uint32_t>{kTab0, kTab1});
  w.set_children(kTab0, std::vector<uint32_t>{kLabel0});
  w.set_children(kTab1, std::vector<uint32_t>{kPill, kLabel1});
  w.set_children(kScWrap, std::vector<uint32_t>{kTrapped});
  w.set_children(kScroll, std::vector<uint32_t>{kSection});
  w.set_children(kSection, std::vector<uint32_t>{kStickyHdr});
  CHECK(submit(host, w, frame));

  NSView *ctrlHost = [root nativeViewForNodeId:kControlHost]; CHECK(ctrlHost != nil);
  NSButton *nativeBtn = [[NSButton alloc] initWithFrame:NSMakeRect(0, 0, 60, 30)];
  [ctrlHost addSubview:nativeBtn];
  // kStage (20..100, 20..60) tx=+100 + rot 90deg -> painted (140..180, 0..80); nativeBtn (145..175, 10..70).
  CHECK(hit(root, NSMakePoint(160, 40)) == nativeBtn && hit(root, NSMakePoint(160, 15)) == nativeBtn);
  CHECK(hit(root, NSMakePoint(60, 40)) != nativeBtn);
  // Sheared S(2, 1) * R(90deg) + tx=120:
  CHECK(w.set_f32(kStage, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 120.0f));
  CHECK(w.set_f32(kStage, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 2.0f));
  CHECK(submit(host, w, frame));
  CHECK(hit(root, NSMakePoint(205, 40)) == nativeBtn && hit(root, NSMakePoint(60, 40)) != nativeBtn);
  // Singular scale(0, 1) makes the subtree unhittable.
  CHECK(w.set_f32(kStage, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 0.0f));
  CHECK(submit(host, w, frame));
  CHECK(hit(root, NSMakePoint(180, 40)) != nativeBtn);

  // Cross-parent z_index: Label0 and Label1 are promoted into TabBar above Tab0/Tab1/Pill.
  NSView *tabBarV = [root nativeViewForNodeId:kTabBar], *tab0V = [root nativeViewForNodeId:kTab0];
  NSView *tab1V = [root nativeViewForNodeId:kTab1], *label0V = [root nativeViewForNodeId:kLabel0];
  NSView *pillV = [root nativeViewForNodeId:kPill], *label1V = [root nativeViewForNodeId:kLabel1];
  NSView *scWrapV = [root nativeViewForNodeId:kScWrap], *trappedV = [root nativeViewForNodeId:kTrapped];
  CHECK(label0V.superview == tabBarV && label1V.superview == tabBarV && trappedV.superview == scWrapV);
  const NSUInteger idxTab1 = [tabBarV.subviews indexOfObjectIdenticalTo:tab1V];
  const NSUInteger idxLabel0 = [tabBarV.subviews indexOfObjectIdenticalTo:label0V];
  const NSUInteger idxLabel1 = [tabBarV.subviews indexOfObjectIdenticalTo:label1V];
  CHECK(idxTab1 != NSNotFound && idxLabel0 != NSNotFound && idxLabel1 != NSNotFound && idxLabel0 > idxTab1 && idxLabel1 > idxLabel0);
  CHECK(hit(root, NSMakePoint(70, 180)) == label0V && hit(root, NSMakePoint(25, 180)) == pillV);
  // Un-promoting: clearing Label0's z_index returns it to Tab0 and Pill now covers it.
  CHECK(w.set_none(kLabel0, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX));
  CHECK(submit(host, w, frame));
  CHECK(label0V.superview == tab0V && hit(root, NSMakePoint(70, 180)) == pillV);
  // Promoted sticky header sits at host-relative (10, 40) in kScroll's documentView and tracks live scroll to y=80 (not 50!).
  NSView *scrollV = [root nativeViewForNodeId:kScroll], *stickyV = [root nativeViewForNodeId:kStickyHdr];
  NSScrollView *macScroll = [scrollV isKindOfClass:[NSScrollView class]] ? (NSScrollView *)scrollV : nil;
  CHECK(macScroll != nil && stickyV.superview == macScroll.documentView);
  CHECK(std::fabs(stickyV.frame.origin.x - 10.0) < 0.5 && std::fabs(stickyV.frame.origin.y - 40.0) < 0.5);
  [macScroll.contentView scrollToPoint:NSMakePoint(0.0, 80.0)];
  [macScroll reflectScrolledClipView:macScroll.contentView];
  CHECK(std::fabs(stickyV.frame.origin.x - 10.0) < 0.5 && std::fabs(stickyV.frame.origin.y - 80.0) < 0.5);
  // Incremental `syncFromScene` (`sticky_index.refresh_all`) preserves promoted sticky origin `(10, 80)`.
  CHECK(w.set(kSection, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, 0xFFFDFDFDu));
  CHECK(submit(host, w, frame));
  CHECK(stickyV.superview == macScroll.documentView && std::fabs(stickyV.frame.origin.x - 10.0) < 0.5 && std::fabs(stickyV.frame.origin.y - 80.0) < 0.5);
  [window close];
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_contents_wrapper_and_overflow_hit_testing();
    test_hit_outset_priority_and_clipping();
    test_transformed_native_hit_testing_and_cross_parent_z_index();
    test_live_kitchen_sink_hit_outset();
    test_live_kitchen_sink_3d_card_flip();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "macos_hit_test_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("macos_hit_test_test: ok\n");
  return 0;
}
