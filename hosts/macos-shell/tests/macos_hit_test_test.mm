// macOS hit-testing over the real `libnve_runtime` (CSS semantics):
// - a `display: contents` wrapper around the whole app (as `ShortcutProvider`) gets no `NSView`, so
//   no 0x0 view swallows the UI: `-hitTest:` lands on the pressable view and a synthetic click
//   through `-[NSWindow sendEvent:]` on an inactive window reaches the press path; a label keeps
//   passing hits to its button after AppKit attaches its own recognizer to it;
// - toggling the wrapper to a box and back reparents the views without breaking hit-testing;
// - a child overflowing an `overflow: visible` parent stays hittable, the parent's own box still
//   hits the parent, and the same child under `overflow: hidden` is clipped from hit-testing.
#import <AppKit/AppKit.h>

#import "NveAppleComponentHost.h"
#import "RCTNveMacComponentView.h"

#include <nve/host/nve2_writer.hpp>

#include <cstdio>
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
@interface NveRecordingMacView : RCTNveMacComponentView
@property (nonatomic) std::vector<uint32_t> presses;
@end

@implementation NveRecordingMacView
- (void)simulatePressOnNodeId:(uint32_t)nodeId atPoint:(CGPoint)point {
  _presses.push_back(nodeId);
  [super simulatePressOnNodeId:nodeId atPoint:point];
}
@end

namespace {

using nve::host::length_points;
using nve::host::Nve2Writer;

// ROOT(1) -> wrapper(2, display: contents) -> [panel(3) 200x100 padding 10 -> button(4) 80x30
// pressable -> label(5) "Go"; parent(6) 50x50 -> child(7) 40x40 margin-left 60, pressable].
constexpr uint32_t kRoot = 1u, kWrapper = 2u, kPanel = 3u, kButton = 4u, kLabel = 5u, kParent = 6u, kChild = 7u;

void size(Nve2Writer &w, uint32_t node, float width, float height) {
  CHECK(w.set(node, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_WIDTH, length_points(width)));
  CHECK(w.set(node, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_HEIGHT, length_points(height)));
}

void pressable(Nve2Writer &w, uint32_t node) {
  CHECK(w.set_events(node, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_EVENTS_WORD,
                     NVE_INTERACTION_EVENT_SET_PRESS));
}

bool submit(NveAppleComponentHost *host, Nve2Writer &w, uint64_t &frame) {
  const std::span<const uint8_t> bytes = w.finish(++frame);
  return [host submitNve2Frame:[NSData dataWithBytes:bytes.data() length:bytes.size()]];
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
  NveRecordingMacView *root = [[NveRecordingMacView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
  NveAppleComponentHost *host = root.nveHost;
  CHECK(host != nil);
  if (host == nil) return;
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                 styleMask:NSWindowStyleMaskBorderless
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  window.contentView = root;
  [window setFrameOrigin:NSMakePoint(-20000, -20000)];  // on screen for event delivery, out of sight
  [window orderFrontRegardless];
  [host updateSurfaceWidth:400.0f height:300.0f scaleFactor:2.0f];

  Nve2Writer w;
  uint64_t frame = 0u;
  for (uint32_t id = kRoot; id <= kChild; ++id) w.create(id);
  w.set_children(kRoot, std::vector<uint32_t>{kWrapper});
  w.set_children(kWrapper, std::vector<uint32_t>{kPanel, kParent});
  w.set_children(kPanel, std::vector<uint32_t>{kButton});
  w.set_children(kButton, std::vector<uint32_t>{kLabel});
  w.set_children(kParent, std::vector<uint32_t>{kChild});
  CHECK(w.set(kWrapper, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_DISPLAY, NVE_DISPLAY_CONTENTS));
  size(w, kPanel, 200.0f, 100.0f);
  for (const NveFieldSpec f : {NVE_TABLE_LAYOUT_PADDING_LEFT, NVE_TABLE_LAYOUT_PADDING_TOP}) {
    CHECK(w.set(kPanel, NVE_TABLE_LAYOUT_DESC, f, length_points(10.0f)));
  }
  size(w, kButton, 80.0f, 30.0f);
  pressable(w, kButton);
  CHECK(w.set_str(kLabel, NVE_TABLE_TEXT_DESC, NVE_TABLE_TEXT_TEXT, "Go"));
  size(w, kParent, 50.0f, 50.0f);
  size(w, kChild, 40.0f, 40.0f);
  CHECK(w.set(kChild, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_MARGIN_LEFT, length_points(60.0f)));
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
  CHECK(w.set(kParent, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_OVERFLOW_X, NVE_OVERFLOW_HIDDEN));
  CHECK(w.set(kParent, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_OVERFLOW_Y, NVE_OVERFLOW_HIDDEN));
  CHECK(submit(host, w, frame));
  CHECK(parent.layer.masksToBounds);
  CHECK([host nodeIdForNativeView:hit(root, NSMakePoint(80, 120))] == 0u);
  CHECK(hit(root, NSMakePoint(25, 125)) == parent);
  click(window, root, NSMakePoint(80, 120));
  CHECK(root.presses.size() == 2u);

  // A radius alone does not clip (CSS): back to `visible` with a rounded parent.
  CHECK(w.set(kParent, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_OVERFLOW_X, NVE_OVERFLOW_VISIBLE));
  CHECK(w.set(kParent, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_OVERFLOW_Y, NVE_OVERFLOW_VISIBLE));
  CHECK(w.set_f32(kParent, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BORDER_RADIUS, 8.0f));
  CHECK(submit(host, w, frame));
  CHECK(!parent.layer.masksToBounds && parent.layer.cornerRadius == 8.0);
  CHECK(hit(root, NSMakePoint(80, 120)) == child);

  // The wrapper gains a box (a view holding panel and parent), then loses it again.
  CHECK(w.set(kWrapper, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_DISPLAY, NVE_DISPLAY_FLEX));
  size(w, kWrapper, 400.0f, 300.0f);
  CHECK(submit(host, w, frame));
  NSView *wrapper = [root nativeViewForNodeId:kWrapper];
  CHECK(wrapper != nil && wrapper.superview == content && panel.superview == wrapper && parent.superview == wrapper);
  CHECK(hit(root, NSMakePoint(50, 25)) == button && hit(root, NSMakePoint(80, 120)) == child);
  CHECK(w.set(kWrapper, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_DISPLAY, NVE_DISPLAY_CONTENTS));
  CHECK(submit(host, w, frame));
  CHECK([root nativeViewForNodeId:kWrapper] == nil && wrapper.superview == nil);
  CHECK(panel.superview == content && parent.superview == content && no_empty_wrappers(root));
  click(window, root, NSMakePoint(50, 25));
  CHECK(root.presses == (std::vector<uint32_t>{kButton, kChild, kButton}));
  [window close];
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_contents_wrapper_and_overflow_hit_testing();
  }
  if (g_failures != 0) {
    std::fprintf(stderr, "macos_hit_test_test: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("macos_hit_test_test: ok\n");
  return 0;
}
