// Kitchen-sink Motion section's animation card on real AppKit views: the app's motion hooks
// (`NV_IFACE_TICK_HOOKS`) play on this host's own frame loop (the wake callback and the
// `CADisplayLink` it arms; nothing here calls `renderFrame`). "Hide card" fades the `Presence` card
// out and unmounts its native view, "Show card" brings it back, the tab pill (an in-place shared
// element) flies there on its layer transform, the `animate-spin` keyframes rotate the spinner's
// layer, and "Play timeline" / "Spring puck" animate the bars' `scaleY` and the puck's
// `translateX` motion values with no store commit. Every transform check compares the real
// `CALayer` geometry (corners mapped through `layer.transform`) with the published `nv.transform`
// matrix, at rest, mid-flight and settled. Runs against `NV_TEST_KITCHEN_SINK_DYLIB` (skips
// without it).

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

#import <nv/apple/component_host.h>
#import <nv/apple/node_press.h>
#import <nv/image/apple/plugin.h>
#import <nv/macos_shell/component_view.h>
#import <nv/svg/apple/plugin.h>
#import <nv/text_input/apple/plugin.h>

#include <nv/host/bound_table.hpp>
#include <nv/host/transform.hpp>

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <functional>
#include <optional>
#include <string_view>

namespace {

int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

/// The host under test. With `g_host_paced`, frames come only from the host's own pacing (the
/// runtime's wake callback and the display link it arms for `NV_TICK_DEMAND_NEXT_FRAME`), the
/// path a live app runs; a host that is not woken, or stops its display link mid-animation,
/// fails the checks below. Without display frames (asleep or headless), `pump` renders by hand.
NvAppleComponentHost *g_host = nil;
bool g_host_paced = false;

void pump(NSTimeInterval secs) {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:secs]];
  if (!g_host_paced) [g_host renderFrame];
}

}  // namespace

@interface NvMotionFrameProbe : NSObject
@property (nonatomic) int frames;
- (void)onFrame:(id)sender;
@end
@implementation NvMotionFrameProbe
- (void)onFrame:(id)sender { (void)sender; ++_frames; }
@end

namespace {

/// Whether `view`'s window receives display frames (on screen, display awake).
bool window_gets_display_frames(NSView *view) {
  if (@available(macOS 14.0, *)) {
    NvMotionFrameProbe *probe = [NvMotionFrameProbe new];
    CADisplayLink *link = [view displayLinkWithTarget:probe selector:@selector(onFrame:)];
    [link addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.3]];
    [link invalidate];
    return probe.frames >= 3;
  }
  return false;
}

NSView *find_view(NSView *root, const std::function<bool(NSView *)> &pred) {
  if (pred(root)) return root;
  for (NSView *sub in root.subviews) {
    if (NSView *hit = find_view(sub, pred)) return hit;
  }
  return nil;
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

/// Painted box of `v` in `root`'s coordinates (its bounds through every layer transform).
NSRect painted(NSView *root, NSView *v) {
  if (v == nil || v.layer == nil || root.layer == nil) return NSZeroRect;
  return [v.layer convertRect:v.layer.bounds toLayer:root.layer];
}

/// The node tagged `test_id`: its native view and its sealed published `nv.transform` (identity
/// without a row; `view == nil` when the node is missing).
struct Tagged {
  NSView *view = nil;
  nv::host::Transform2D transform;
};

Tagged tagged(RCTNvMacComponentView *view, std::string_view test_id) {
  __block Tagged out;
  __block uint32_t node = 0u;
  NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:view];
  [host withSceneReader:^(const nv::host::SceneReader &scene) {
    nv::host::BoundTable debug_id, transform;
    debug_id.bind(scene, NV_TABLE_DEBUG_ID_DESC);
    transform.bind(scene, NV_TABLE_TRANSFORM_DESC);
    for (uint32_t i = 1; i < scene.node_capacity(); ++i) {
      if (!scene.is_live(i)) continue;
      const nv::host::RowRef id = debug_id.at(i);
      if (!id.present() || id.str(NV_TABLE_DEBUG_ID_TEST_ID, scene) != test_id) continue;
      out.transform = nv::host::Transform2D::read(transform.at(i));
      node = nv::host::make_node_id(i, scene.row(i)->generation);
      return;
    }
  }];
  if (node != 0u) out.view = [host nativeViewForNodeId:node];
  return out;
}

/// The node's layer paints exactly its published matrix: each corner of its layout box lands
/// at `frame.origin + M * corner` in its (flipped) superview, within half a point.
bool paints_published(RCTNvMacComponentView *view, std::string_view test_id, bool report = true) {
  const Tagged t = tagged(view, test_id);
  if (t.view == nil || t.view.superview == nil || !t.view.superview.isFlipped) return false;
  const NSRect f = t.view.frame;
  const nv::host::Affine2D m =
      t.transform.matrix(static_cast<float>(f.size.width), static_cast<float>(f.size.height));
  for (const NSPoint p : {NSMakePoint(0, 0), NSMakePoint(f.size.width, 0), NSMakePoint(0, f.size.height),
                          NSMakePoint(f.size.width, f.size.height)}) {
    const CGPoint got = [t.view.layer convertPoint:p toLayer:t.view.superview.layer];
    const auto x = static_cast<float>(p.x), y = static_cast<float>(p.y);
    const double want_x = f.origin.x + (m.a * x + m.c * y + m.tx);
    const double want_y = f.origin.y + (m.b * x + m.d * y + m.ty);
    if (std::fabs(got.x - want_x) > 0.5 || std::fabs(got.y - want_y) > 0.5) {
      if (!report) return false;
      std::fprintf(stderr, "  %.*s corner (%.1f, %.1f): layer paints (%.2f, %.2f), published (%.2f, %.2f)\n",
                   static_cast<int>(test_id.size()), test_id.data(), p.x, p.y, got.x, got.y, want_x, want_y);
      CALayer *l = t.view.layer;
      const CATransform3D tr = l.transform;
      std::fprintf(stderr, "    frame (%.1f %.1f %.1f %.1f) pos (%.1f %.1f) bounds (%.1f %.1f %.1f %.1f) anchor (%.2f %.2f) flipped %d/%d m [%.3f %.3f %.3f %.3f %.2f %.2f]\n",
                   f.origin.x, f.origin.y, f.size.width, f.size.height, l.position.x, l.position.y, l.bounds.origin.x, l.bounds.origin.y, l.bounds.size.width, l.bounds.size.height,
                   l.anchorPoint.x, l.anchorPoint.y, l.geometryFlipped, t.view.superview.layer.geometryFlipped, tr.m11, tr.m12, tr.m21, tr.m22, tr.m41, tr.m42);
      return false;
    }
  }
  return true;
}

float published(RCTNvMacComponentView *view, std::string_view test_id, float nv::host::Transform2D::*field) {
  return tagged(view, test_id).transform.*field;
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
    // On screen, the host's own display link drives every frame below; an offscreen window (or
    // a sleeping / headless display) gets no display frames, so `pump` renders by hand instead.
    [window orderFrontRegardless];
    g_host_paced = window_gets_display_frames(view);
    std::printf("motion card: frames %s\n", g_host_paced ? "paced by the host's display link" : "rendered by hand (no display frames)");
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

    // 2. Shared element: the tab pill flies to the pressed tab on its layer transform (a FLIP
    // inversion that decays to identity) and settles there.
    NSView *tab2 = label_view(view, @"Sent");
    auto pill = [&] { return tagged(view, "ks-anim-tab-pill").view; };
    CHECK(tab2 != nil && pill() != nil);
    if (tab2 != nil && pill() != nil) {
      const CGFloat before = NSMidX(painted(view, pill()));
      CHECK(paints_published(view, "ks-anim-tab-pill"));
      press(view, @"Sent");
      bool flew = false;
      CHECK(await([&] {
        if (pill() != nil && !CATransform3DIsIdentity(pill().layer.transform)) {
          flew = flew || paints_published(view, "ks-anim-tab-pill", false);
        }
        return flew;
      }, 1.0));
      CHECK(await([&] { return pill() != nil && std::fabs(NSMidX(painted(view, pill())) - NSMidX(painted(view, tab2))) < 2.0; }, 3.0));
      CHECK(std::fabs(NSMidX(painted(view, pill())) - before) > 40.0);
      CHECK(paints_published(view, "ks-anim-tab-pill"));
    }

    // Keyframes: `animate-spin` keeps rotating the spinner's layer by the published angle.
    const float spin0 = published(view, "ks-anim-spin", &nv::host::Transform2D::rotate_deg);
    CHECK(paints_published(view, "ks-anim-spin"));
    CHECK(await([&] {
      return std::fabs(published(view, "ks-anim-spin", &nv::host::Transform2D::rotate_deg) - spin0) > 20.0f &&
             paints_published(view, "ks-anim-spin", false);
    }, 2.0));
    CHECK(!CATransform3DIsIdentity(tagged(view, "ks-anim-spin").view.layer.transform));

    // 3. Motion values: "Play timeline" springs the bars' scale away from rest and back, and
    // "Spring puck" springs the puck's translate_x to 192, driven by the host's frame loop alone;
    // the layers paint every sampled value.
    const auto bar_scale = [&] { return published(view, "ks-anim-bar-0", &nv::host::Transform2D::scale_y); };
    const auto puck_x = [&] { return published(view, "ks-anim-puck", &nv::host::Transform2D::translate_x); };
    const float rest = bar_scale();
    CHECK(std::fabs(rest - 0.25f) < 1e-3f);
    CHECK(paints_published(view, "ks-anim-bar-0"));
    press(view, @"Play timeline");
    CHECK(await([&] { return std::fabs(bar_scale() - rest) > 0.1f && paints_published(view, "ks-anim-bar-0", false); }, 1.5));
    CHECK(await([&] { return std::fabs(bar_scale() - rest) < 1e-3f; }, 4.0));
    CHECK(paints_published(view, "ks-anim-bar-0"));
    CHECK(std::fabs(puck_x()) < 1e-3f);
    const CGFloat puck_rest = NSMinX(painted(view, tagged(view, "ks-anim-puck").view));
    press(view, @"Spring puck");
    CHECK(await([&] { return puck_x() > 150.0f && paints_published(view, "ks-anim-puck", false); }, 1.5));
    CHECK(await([&] { return std::fabs(puck_x() - 192.0f) < 0.5f; }, 4.0));
    CHECK(paints_published(view, "ks-anim-puck"));
    CHECK(std::fabs(NSMinX(painted(view, tagged(view, "ks-anim-puck").view)) - puck_rest - 192.0) < 0.5);

    // A window resize relayouts every view: transformed layers keep their layout frames and
    // matrices (no frame-under-transform distortion).
    [window setContentSize:NSMakeSize(1100, 3200)];
    view.frame = NSMakeRect(0, 0, 1100, 3200);
    pump(0.05);
    pump(0.05);
    CHECK(paints_published(view, "ks-anim-bar-0"));
    CHECK(paints_published(view, "ks-anim-puck"));
    CHECK(paints_published(view, "ks-anim-spin"));

    if (g_failures == 0) std::printf("motion card: OK\n");
  }
  return g_failures == 0 ? 0 : 1;
}
