// Kitchen-sink Motion section's animation card on real AppKit views: the app's motion hooks
// (`NV_IFACE_TICK_HOOKS`) play on this host's frame loop. "Hide card" fades the `Presence` card
// out and unmounts its native view, "Show card" brings it back, the tab pill (an in-place shared
// element) settles under the pressed tab, and "Play timeline" / "Spring puck" animate the bars'
// and puck's motion values in the published scene with no store commit. (This backend does not
// paint `Transform` on its layers yet, so those two read the scene, not the layers.) Runs
// against `NV_TEST_KITCHEN_SINK_DYLIB` (skips without it).

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

#import <nv/apple/component_host.h>
#import <nv/apple/node_press.h>
#import <nv/image/apple/plugin.h>
#import <nv/macos_shell/component_view.h>
#import <nv/svg/apple/plugin.h>
#import <nv/text_input/apple/plugin.h>

#include <nv/host/bound_table.hpp>

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <functional>
#include <string_view>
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

/// The host under test; `pump` renders a frame each step, standing in for the display link of
/// a window on screen (this offscreen test window gets none).
NvAppleComponentHost *g_host = nil;

void pump(NSTimeInterval secs) {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:secs]];
  [g_host renderFrame];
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

/// Published `nv.transform` field of the node tagged `test_id` (`fallback` without a row; NaN
/// when the node is missing).
float published(RCTNvMacComponentView *view, std::string_view test_id, NvFieldSpec field, float fallback) {
  __block float out = NAN;
  NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:view];
  [host withSceneReader:^(const nv::host::SceneReader &scene) {
    nv::host::BoundTable debug_id, transform;
    debug_id.bind(scene, NV_TABLE_DEBUG_ID_DESC);
    transform.bind(scene, NV_TABLE_TRANSFORM_DESC);
    for (uint32_t i = 1; i < scene.node_capacity(); ++i) {
      if (!scene.is_live(i)) continue;
      const nv::host::RowRef id = debug_id.at(i);
      if (!id.present() || id.str(NV_TABLE_DEBUG_ID_TEST_ID, scene) != test_id) continue;
      const nv::host::RowRef t = transform.at(i);
      out = t.present() ? t.opt_f32(field).value_or(fallback) : fallback;
      return;
    }
  }];
  return out;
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
    g_host = [NvAppleComponentHost hostForRootView:view];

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

    // 3. Motion values: "Play timeline" springs the bars' scale away from rest and back, and
    // "Spring puck" springs the puck's translate_x to 192, driven by the host's frame loop alone.
    const float rest = published(view, "ks-anim-bar-0", NV_TABLE_TRANSFORM_SCALE_Y, 1.0f);
    CHECK(std::fabs(rest - 0.25f) < 1e-3f);
    press(view, @"Play timeline");
    CHECK(await([&] { return std::fabs(published(view, "ks-anim-bar-0", NV_TABLE_TRANSFORM_SCALE_Y, 1.0f) - rest) > 0.1f; }, 1.5));
    CHECK(await([&] { return std::fabs(published(view, "ks-anim-bar-0", NV_TABLE_TRANSFORM_SCALE_Y, 1.0f) - rest) < 1e-3f; }, 4.0));
    CHECK(std::fabs(published(view, "ks-anim-puck", NV_TABLE_TRANSFORM_TRANSLATE_X, 0.0f)) < 1e-3f);
    press(view, @"Spring puck");
    CHECK(await([&] { return published(view, "ks-anim-puck", NV_TABLE_TRANSFORM_TRANSLATE_X, 0.0f) > 150.0f; }, 1.5));
    CHECK(await([&] { return std::fabs(published(view, "ks-anim-puck", NV_TABLE_TRANSFORM_TRANSLATE_X, 0.0f) - 192.0f) < 0.5f; }, 4.0));

    if (g_failures == 0) std::printf("motion card: OK\n");
  }
  return g_failures == 0 ? 0 : 1;
}
