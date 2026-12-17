// Kitchen-sink rolling balance (`TransitionText`, Overview typography card) on real AppKit views:
// pressing "+£2.50" hands the leaving and arriving digits' rolls and fades to Core Animation on
// their own layers, the balance's accessibility label is the new amount at once, and once the
// roll settles the leaving digits' views are gone and no animation is left on any layer. With
// `NV_SHOTS_DIR` the window is captured at rest, mid-roll and settled. Runs against
// `NV_TEST_KITCHEN_SINK_DYLIB` (skips without it).

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

#import <nv/apple/component_host.h>
#import <nv/image/apple/plugin.h>
#import <nv/macos_shell/component_view.h>
#import <nv/svg/apple/plugin.h>
#import <nv/text_input/apple/plugin.h>

#include <nv/host/bound_table.hpp>

#include <cstdio>
#include <cstdlib>
#include <functional>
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

NvAppleComponentHost *g_host = nil;

void pump(NSTimeInterval secs) {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:secs]];
}

bool await(const std::function<bool()> &cond, double secs = 6.0) {
  for (int i = 0; i < static_cast<int>(secs * 100.0); ++i) {
    if (cond()) return true;
    pump(0.01);
  }
  return cond();
}

/// Native view of the node tagged `test_id` (nil when missing).
NSView *tagged(RCTNvMacComponentView *view, std::string_view test_id) {
  __block uint32_t node = 0u;
  [g_host withSceneReader:^(const nv::host::SceneReader &scene) {
    nv::host::BoundTable debug_id;
    debug_id.bind(scene, NV_TABLE_DEBUG_ID_DESC);
    for (uint32_t i = 1; i < scene.node_capacity(); ++i) {
      if (!scene.is_live(i)) continue;
      const nv::host::RowRef id = debug_id.at(i);
      if (id.present() && id.str(NV_TABLE_DEBUG_ID_TEST_ID, scene) == test_id) {
        node = nv::host::make_node_id(i, scene.row(i)->generation);
        return;
      }
    }
  }];
  (void)view;
  return node != 0u ? [g_host nativeViewForNodeId:node] : nil;
}

/// Running Core Animation animations on `root` and every layer below it.
size_t animations(CALayer *root) {
  size_t n = root.animationKeys.count;
  for (CALayer *sub in root.sublayers) n += animations(sub);
  return n;
}

/// Views below `root` (the balance's glyph slots, rollers and paragraphs).
size_t views(NSView *root) {
  size_t n = root.subviews.count;
  for (NSView *sub in root.subviews) n += views(sub);
  return n;
}

/// Renders the content's presentation layers (what Core Animation shows at this instant).
void shot(NSWindow *window, const char *name) {
  const char *dir = std::getenv("NV_SHOTS_DIR");
  if (dir == nullptr || *dir == '\0') return;
  CALayer *root = window.contentView.layer;
  CALayer *shown = root.presentationLayer ?: root;
  const CGSize size = root.bounds.size;
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                  pixelsWide:static_cast<NSInteger>(size.width)
                                                                  pixelsHigh:static_cast<NSInteger>(size.height)
                                                               bitsPerSample:8
                                                             samplesPerPixel:4
                                                                    hasAlpha:YES
                                                                    isPlanar:NO
                                                              colorSpaceName:NSDeviceRGBColorSpace
                                                                 bytesPerRow:0
                                                                bitsPerPixel:0];
  NSGraphicsContext *ctx = [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
  CGContextRef cg = ctx.CGContext;
  if (root.geometryFlipped || window.contentView.isFlipped) {
    CGContextTranslateCTM(cg, 0, size.height);
    CGContextScaleCTM(cg, 1, -1);
  }
  [shown renderInContext:cg];
  NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
  [png writeToFile:[NSString stringWithFormat:@"%s/appkit-rolling-%s.png", dir, name] atomically:YES];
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
    RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 900, 2600)];
    [view registerTablePlugin:nv::svg::apple::make_svg_paint_component()];
    [view registerTablePlugin:nv::image::apple::make_image_view_component()];
    [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 900, 2600)
                                                   styleMask:NSWindowStyleMaskTitled
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.contentView = view;
    [window orderFrontRegardless];
    NSError *err = nil;
    CHECK([view loadNvDylibAtPath:@(dylib) surfaceId:1u error:&err]);
    CHECK([view applyPropsDictionary:@{@"section" : @"overview"}]);
    g_host = [NvAppleComponentHost hostForRootView:view];

    NSView *balance = nil;
    CHECK(await([&] { return (balance = tagged(view, "ks-type-balance-tabular")) != nil; }));
    if (balance == nil) return 1;
    CHECK([balance.accessibilityLabel isEqualToString:@"£32.50"]);
    pump(0.5);
    const size_t rest_views = views(balance);
    CHECK(animations(balance.layer) == 0u);
    shot(window, "0-rest");

    NSView *add = tagged(view, "ks-type-add");
    CHECK(add != nil && [add respondsToSelector:@selector(nvNodeId)]);
    if (add == nil) return 1;
    [view simulatePressOnNodeId:((NvAppleContainerView *)add).nvNodeId atPoint:CGPointMake(2, 2)];

    // £32.50 → £35.00: the units and both cents digits change, each leaving and arriving glyph
    // rolls and fades on its own layer.
    CHECK(await([&] { return animations(balance.layer) >= 4u; }, 1.0));
    std::printf("mid-roll: %zu layer animations, %zu views (at rest %zu)\n", animations(balance.layer),
                views(balance), rest_views);
    CHECK(views(balance) > rest_views);
    CHECK([balance.accessibilityLabel isEqualToString:@"£35.00"]);
    shot(window, "1-mid");
    pump(0.08);
    shot(window, "2-mid");

    CHECK(await([&] { return animations(balance.layer) == 0u && views(balance) == rest_views; }, 4.0));
    std::printf("settled: %zu layer animations, %zu views\n", animations(balance.layer), views(balance));
    shot(window, "3-done");

    if (g_failures != 0) {
      std::fprintf(stderr, "rolling balance: %d failure(s)\n", g_failures);
      return 1;
    }
    std::printf("rolling balance: OK\n");
    return 0;
  }
}
