// Kitchen-sink Motion section's animation card on real AppKit views: the app's motion hooks
// (`NV_IFACE_TICK_HOOKS`) play on this host. "Hide card" fades the `Presence` card out and
// unmounts its native view, "Show card" brings it back, the tab pill (an in-place shared
// element) moves to the pressed tab, "Spring puck" moves the puck's layer, and "Play timeline"
// animates the bars' scale. Runs against `NV_TEST_KITCHEN_SINK_DYLIB` (skips without it).

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

#import <nv/apple/component_host.h>
#import <nv/apple/node_press.h>
#import <nv/image/apple/plugin.h>
#import <nv/macos_shell/component_view.h>
#import <nv/svg/apple/plugin.h>
#import <nv/text_input/apple/plugin.h>

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <functional>
#include <vector>

namespace {

int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

void pump(NSTimeInterval secs) {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:secs]];
}

NSView *find_view(NSView *root, const std::function<bool(NSView *)> &pred) {
  if (pred(root)) return root;
  for (NSView *sub in root.subviews) {
    if (NSView *hit = find_view(sub, pred)) return hit;
  }
  return nil;
}

void collect(NSView *root, const std::function<bool(NSView *)> &pred, std::vector<NSView *> &out) {
  if (pred(root)) out.push_back(root);
  for (NSView *sub in root.subviews) collect(sub, pred, out);
}

/// Polls the runloop for up to `secs` until `cond` holds.
bool await(const std::function<bool()> &cond, double secs = 4.0) {
  for (int i = 0; i < static_cast<int>(secs * 100.0); ++i) {
    if (cond()) return true;
    pump(0.01);
  }
  return cond();
}

NSView *label_view(NSView *root, NSString *text) {
  return find_view(root, [text](NSView *v) {
    return [v isKindOfClass:[NSTextField class]] && [((NSTextField *)v).stringValue isEqualToString:text];
  });
}

/// Pressable node whose label subtree reads `label`.
NvAppleContainerView *pressable(NSView *root, NSString *label) {
  NvAppleContainerView *hit = nil;
  await([&] {
    hit = (NvAppleContainerView *)find_view(root, [label](NSView *v) {
      if (![v isKindOfClass:[NvAppleContainerView class]] || !nv::apple::takes_node_presses(v)) return false;
      if ([v.accessibilityLabel isEqualToString:label]) return true;
      return label_view(v, label) != nil;
    });
    return hit != nil;
  });
  return hit;
}

void press(RCTNvMacComponentView *view, NSString *label) {
  NvAppleContainerView *target = pressable(view, label);
  CHECK(target != nil);
  if (target == nil) {
    std::fprintf(stderr, "  no pressable '%s'\n", label.UTF8String);
    return;
  }
  [view simulatePressOnNodeId:target.nvNodeId atPoint:CGPointMake(2, 2)];
}

/// Painted box of `v` in window coordinates (frame plus its layer transform).
NSRect painted(NSView *v) {
  if (v == nil) return NSZeroRect;
  NSRect r = [v convertRect:v.bounds toView:nil];
  CALayer *layer = v.layer;
  if (layer != nil && !CATransform3DIsIdentity(layer.transform)) {
    const CGAffineTransform t = CATransform3DGetAffineTransform(layer.transform);
    const NSPoint c = NSMakePoint(NSMidX(r), NSMidY(r));
    const CGFloat w = r.size.width * std::fabs(t.a), h = r.size.height * std::fabs(t.d);
    r = NSMakeRect(c.x + t.tx - w / 2.0, c.y - t.ty - h / 2.0, w, h);
  }
  return r;
}

double presentation_scale_y(NSView *v) {
  CALayer *layer = v.layer.presentationLayer ?: v.layer;
  return [[layer valueForKeyPath:@"transform.scale.y"] doubleValue];
}

bool sized(NSView *v, CGFloat w, CGFloat h) {
  return std::fabs(v.frame.size.width - w) < 0.5 && std::fabs(v.frame.size.height - h) < 0.5;
}

}  // namespace

int main() {
  @autoreleasepool {
    const char *dylib = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
    if (dylib == nullptr || *dylib == '\0') {
      std::printf("SKIP: NV_TEST_KITCHEN_SINK_DYLIB unset\n");
      return 0;
    }
    [NSApplication sharedApplication];
    RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 1280, 3200)];
    [view registerTablePlugin:nv::svg::apple::make_svg_paint_component()];
    [view registerTablePlugin:nv::image::apple::make_image_view_component()];
    [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 1280, 3200)
                                                   styleMask:NSWindowStyleMaskTitled
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.contentView = view;
    NSError *err = nil;
    CHECK([view loadNvDylibAtPath:@(dylib) surfaceId:1u error:&err]);
    CHECK([view applyPropsDictionary:@{@"section" : @"motion"}]);

    // 1. Presence: the card is mounted; "Hide card" fades it out and unmounts its view.
    CHECK(await([&] { return label_view(view, @"Entered with SlideInUp") != nil; }));
    press(view, @"Hide card");
    CHECK(await([&] { return label_view(view, @"Show card") != nil; }, 1.0));
    CHECK(await([&] { return label_view(view, @"Entered with SlideInUp") == nil; }, 3.0));
    press(view, @"Show card");
    CHECK(await([&] { return label_view(view, @"Entered with SlideInUp") != nil; }, 2.0));

    // 2. Shared element: the tab pill (84 x 30 accent box) settles under the pressed tab.
    NSView *tab2 = label_view(view, @"Sent");
    auto pill = [&] {
      std::vector<NSView *> boxes;
      collect(view, [](NSView *v) { return sized(v, 84.0, 30.0) && v.subviews.count == 0; }, boxes);
      return boxes.empty() ? (NSView *)nil : boxes.front();
    };
    CHECK(tab2 != nil && pill() != nil);
    if (tab2 != nil && pill() != nil) {
      const CGFloat before = NSMidX(painted(pill()));
      press(view, @"Sent");
      CHECK(await([&] { return pill() != nil && std::fabs(NSMidX(painted(pill())) - NSMidX(painted(tab2))) < 2.0; }, 3.0));
      CHECK(std::fabs(NSMidX(painted(pill())) - before) > 40.0);
    }

    // 3. Motion values: "Play timeline" scales the 12 x 48 bars, then they rest again.
    std::vector<NSView *> bars;
    collect(view, [](NSView *v) { return sized(v, 12.0, 48.0); }, bars);
    CHECK(bars.size() == 6u);
    if (!bars.empty()) {
      const double rest = presentation_scale_y(bars.front());
      press(view, @"Play timeline");
      CHECK(await([&] { return std::fabs(presentation_scale_y(bars.front()) - rest) > 0.1; }, 1.5));
      CHECK(await([&] { return std::fabs(presentation_scale_y(bars.front()) - rest) < 0.01; }, 4.0));
    }

    // 4. "Spring puck" springs the 28 x 28 puck's layer across its track.
    NSView *puck = nil;
    {
      std::vector<NSView *> dots;
      collect(view, [](NSView *v) { return sized(v, 28.0, 28.0) && v.layer.cornerRadius > 13.0; }, dots);
      for (NSView *d : dots) {
        if (puck == nil || NSMinX(d.frame) > NSMinX(puck.frame)) puck = d;  // the pulse dot is left of it
      }
    }
    CHECK(puck != nil);
    if (puck != nil) {
      const CGFloat x0 = NSMidX(painted(puck));
      press(view, @"Spring puck");
      CHECK(await([&] { return NSMidX(painted(puck)) - x0 > 150.0; }, 3.0));
    }

    if (g_failures == 0) std::printf("motion card: OK\n");
  }
  return g_failures == 0 ? 0 : 1;
}
