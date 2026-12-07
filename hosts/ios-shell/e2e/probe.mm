#import "probe.h"
#import "probe_native_component.h"

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import "../RCTNvComponentView.h"
#import "nv_host_modules.generated.h"
#import <UIKit/UIKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/demo_app.hpp>
#import <nv/apple/node_press.h>

#if defined(NV_MOD_BLUR) && NV_MOD_BLUR
#include <nv/blur/nv_blur_tables.generated.h>
#include <nv/host/nv02_writer.hpp>
#endif

#include <array>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <limits>
#include <memory>
#include <string>

@interface NvUiKitSurfaceView (NvIosE2EProbeAccess)
- (void)_handleNodeTap:(UITapGestureRecognizer *)recognizer;
@end

namespace nv::ios::e2e {
namespace {

NSString *label_text(UIView *view) {
  if ([view isKindOfClass:[UILabel class]]) {
    UILabel *lbl = (UILabel *)view;
    return lbl.attributedText.string ?: lbl.text ?: @"";
  }
  return @"";
}

bool is_descendant_of(UIView *child, UIView *ancestor) {
  if (child == nil || ancestor == nil) return false;
  for (UIView *cur = child.superview; cur != nil; cur = cur.superview) {
    if (cur == ancestor) return true;
  }
  return false;
}

NvAppleNodePressRecognizer *find_press_recognizer(UIView *view) {
  for (UIGestureRecognizer *gr in view.gestureRecognizers) {
    if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) {
      return (NvAppleNodePressRecognizer *)gr;
    }
  }
  return nil;
}

double finite_or_zero(CGFloat v) {
  return std::isfinite(static_cast<double>(v)) ? static_cast<double>(v) : 0.0;
}

void pump_main_runloop(double seconds) {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:seconds]];
}

#if defined(NV_MOD_BLUR) && NV_MOD_BLUR
struct RgbaF {
  double r{0.0}, g{0.0}, b{0.0}, a{0.0};
};

bool render_view_rgba(UIView *view, std::vector<uint8_t> &outRgba, size_t &outW, size_t &outH) {
  const CGSize size = view.bounds.size;
  if (size.width <= 0.0 || size.height <= 0.0) return false;
  outW = static_cast<size_t>(std::lround(size.width));
  outH = static_cast<size_t>(std::lround(size.height));
  UIGraphicsImageRendererFormat *fmt = [UIGraphicsImageRendererFormat defaultFormat];
  fmt.scale = 1.0;
  fmt.opaque = NO;
  UIGraphicsImageRenderer *renderer = [[UIGraphicsImageRenderer alloc] initWithSize:size format:fmt];
  UIImage *img = [renderer imageWithActions:^(UIGraphicsImageRendererContext *ctx) {
    (void)ctx;
    [view drawViewHierarchyInRect:view.bounds afterScreenUpdates:YES];
  }];
  CGImageRef cg = img.CGImage;
  if (cg == nullptr) return false;
  outRgba.assign(outW * outH * 4u, 0u);
  CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  CGContextRef bctx = CGBitmapContextCreate(
      outRgba.data(), outW, outH, 8, outW * 4u, cs,
      static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) | static_cast<uint32_t>(kCGBitmapByteOrder32Big));
  CGColorSpaceRelease(cs);
  if (bctx == nullptr) return false;
  CGContextDrawImage(bctx, CGRectMake(0, 0, static_cast<CGFloat>(outW), static_cast<CGFloat>(outH)), cg);
  CGContextRelease(bctx);
  return true;
}

RgbaF sample_rgba(const std::vector<uint8_t> &rgba, size_t w, size_t h, size_t x, size_t y) {
  if (x >= w || y >= h) return {};
  const size_t idx = (y * w + x) * 4u;
  return RgbaF{
      static_cast<double>(rgba[idx]) / 255.0,
      static_cast<double>(rgba[idx + 1u]) / 255.0,
      static_cast<double>(rgba[idx + 2u]) / 255.0,
      static_cast<double>(rgba[idx + 3u]) / 255.0,
  };
}

void set_box(nv::host::Nv02Writer &w, uint32_t node, float left, float top, float width, float height) {
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, nv::host::length_points(left));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, nv::host::length_points(top));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(width));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(height));
}
#endif

void write_marker_and_exit(bool passed,
                           const std::string &detail,
                           uint32_t nodeCount,
                           CGRect buttonFrame,
                           bool hitTestPassed,
                           bool blurUiKitEnabled,
                           bool blurUiKitPassed,
                           bool nativeCompUiKitEnabled,
                           bool nativeCompUiKitPassed,
                           NSString *initialLabel,
                           NSString *postPropsTitle,
                           NSString *postTapLabel,
                           uint32_t emittedCount) {
  NSDictionary<NSString *, id> *payload = @{
    @"status" : passed ? @"PASS" : @"FAIL",
    @"detail" : @(detail.c_str()),
    @"node_count" : @(nodeCount),
    @"hit_test_passed" : @(hitTestPassed),
    @"blur_uikit_enabled" : @(blurUiKitEnabled),
    @"blur_uikit_passed" : @(blurUiKitPassed),
    @"native_component_uikit_enabled" : @(nativeCompUiKitEnabled),
    @"native_component_uikit_passed" : @(nativeCompUiKitPassed),
    @"button_frame" : @[
      @(finite_or_zero(buttonFrame.origin.x)),
      @(finite_or_zero(buttonFrame.origin.y)),
      @(finite_or_zero(buttonFrame.size.width)),
      @(finite_or_zero(buttonFrame.size.height)),
    ],
    @"initial_label" : initialLabel ?: @"",
    @"post_props_title" : postPropsTitle ?: @"",
    @"post_tap_label" : postTapLabel ?: @"",
    @"emitted_events" : @(emittedCount),
  };

  NSError *jsonErr = nil;
  NSData *jsonData = [NSJSONSerialization dataWithJSONObject:payload options:0 error:&jsonErr];
  NSString *json = nil;
  if (jsonData != nil) {
    NSString *raw = [[NSString alloc] initWithData:jsonData encoding:NSUTF8StringEncoding];
    json = [raw stringByAppendingString:@"\n"];
  } else {
    std::fprintf(stderr, "NV_IOS_E2E_ERROR: NSJSONSerialization failed: %s\n",
                 jsonErr.localizedDescription.UTF8String ?: "unknown");
    std::fflush(stderr);
    _exit(1);
  }

  std::fprintf(passed ? stdout : stderr, "NV_IOS_E2E_RESULT: %s", json.UTF8String);
  std::fflush(stdout);
  std::fflush(stderr);

  NSString *resultPath = NSProcessInfo.processInfo.environment[@"NV_IOS_E2E_RESULT_PATH"];
  if (resultPath.length > 0) {
    NSError *writeErr = nil;
    if (![json writeToFile:resultPath atomically:YES encoding:NSUTF8StringEncoding error:&writeErr]) {
      std::fprintf(stderr, "NV_IOS_E2E_ERROR: failed to write result marker to %s: %s\n",
                   resultPath.UTF8String,
                   writeErr.localizedDescription.UTF8String ?: "unknown");
      std::fflush(stderr);
    }
  }
  _exit(passed ? 0 : 1);
}

}  // namespace

bool is_probe_enabled() noexcept {
  NSString *env = NSProcessInfo.processInfo.environment[@"NV_IOS_E2E_PROBE"];
  if ([env isEqualToString:@"1"] || [env.lowercaseString isEqualToString:@"true"]) {
    return true;
  }
  for (NSString *arg in NSProcessInfo.processInfo.arguments) {
    if ([arg isEqualToString:@"--e2e-probe"]) {
      return true;
    }
  }
  return false;
}

void run_probe(RCTNvComponentView *componentView,
               uint32_t surfaceId,
               void (^teardownBlock)(void)) noexcept {
  [NSTimer scheduledTimerWithTimeInterval:0.0
                                  repeats:NO
                                    block:^(NSTimer *timer) {
    (void)timer;
    using nv::apple::DemoApp;

    uint32_t nodeCount = 0;
    CGRect buttonFrame = CGRectZero;
    bool hitTestPassed = false;
#if defined(NV_MOD_BLUR) && NV_MOD_BLUR
    const bool blurUiKitEnabled = true;
#else
    const bool blurUiKitEnabled = false;
#endif
    bool blurUiKitPassed = false;
    bool nativeCompUiKitEnabled = false;
    bool nativeCompUiKitPassed = false;
    NSString *initialLabel = @"";
    NSString *postPropsTitle = @"";
    NSString *postTapLabel = @"";
    auto emittedCount = std::make_shared<std::atomic<uint32_t>>(0u);

    auto fail = [&](const std::string &reason) {
      if (teardownBlock != nil) teardownBlock();
      write_marker_and_exit(false, reason, nodeCount, buttonFrame, hitTestPassed,
                            blurUiKitEnabled, blurUiKitPassed,
                            nativeCompUiKitEnabled, nativeCompUiKitPassed,
                            initialLabel, postPropsTitle, postTapLabel,
                            emittedCount->load(std::memory_order_relaxed));
    };

    if (componentView == nil || componentView.window == nil) {
      fail("RCTNvComponentView is not attached to a live UIWindow");
      return;
    }
    if (CGRectGetWidth(componentView.bounds) <= 0.0 ||
        CGRectGetHeight(componentView.bounds) <= 0.0) {
      fail("RCTNvComponentView bounds are empty after layout");
      return;
    }

    componentView.onNvEvent = ^(NSString *eventName, NSDictionary<NSString *, id> *payload) {
      (void)payload;
      if ([eventName isEqualToString:@"countChanged"]) {
        emittedCount->fetch_add(1u, std::memory_order_relaxed);
      }
    };

    if (![componentView attachNvInterface:&DemoApp::get_interface surfaceId:surfaceId]) {
      fail("attachNvInterface(DemoApp) failed");
      return;
    }
    [componentView renderNvFrame];
    [componentView layoutIfNeeded];
    pump_main_runloop(0.05);

    nodeCount = componentView.nvNodeCount;
    if (nodeCount != 5u) {
      fail("expected 5 nodes from DemoApp, got " + std::to_string(nodeCount));
      return;
    }

    UIView *cardView = [componentView nativeViewForNodeId:DemoApp::kCard];
    UIView *titleView = [componentView nativeViewForNodeId:DemoApp::kTitle];
    UIView *buttonView = [componentView nativeViewForNodeId:DemoApp::kButton];
    UIView *labelView = [componentView nativeViewForNodeId:DemoApp::kLabel];
    if (cardView == nil || titleView == nil || buttonView == nil || labelView == nil) {
      fail("missing realized UIKit subviews for DemoApp nodes");
      return;
    }
    if (!is_descendant_of(titleView, cardView) || !is_descendant_of(buttonView, cardView) ||
        !is_descendant_of(labelView, buttonView)) {
      fail("UIKit superview hierarchy does not match DemoApp scene tree");
      return;
    }

    buttonFrame = buttonView.frame;
    if (CGRectGetWidth(cardView.frame) <= 0.0 || CGRectGetHeight(cardView.frame) <= 0.0 ||
        CGRectGetWidth(titleView.frame) <= 0.0 || CGRectGetHeight(titleView.frame) <= 0.0 ||
        CGRectGetWidth(buttonFrame) <= 0.0 || std::fabs(CGRectGetHeight(buttonFrame) - 44.0) > 1.0 ||
        CGRectGetWidth(labelView.frame) <= 0.0 || CGRectGetHeight(labelView.frame) <= 0.0) {
      fail("laid-out UIKit frame rects invalid (button height must be ~44pt)");
      return;
    }
    NvAppleNodePressRecognizer *pressRecognizer = find_press_recognizer(buttonView);
    if (!buttonView.userInteractionEnabled || pressRecognizer == nil || !pressRecognizer.enabled ||
        pressRecognizer.view != buttonView ||
        buttonView.tag != static_cast<NSInteger>(DemoApp::kButton)) {
      fail("button UIView missing enabled NvAppleNodePressRecognizer / node tag binding");
      return;
    }

    // Real UIKit hit-test from the root component view to the button center.
    const CGPoint tapPoint =
        CGPointMake(CGRectGetMidX(buttonView.bounds), CGRectGetMidY(buttonView.bounds));
    const CGPoint hitPoint = [componentView convertPoint:tapPoint fromView:buttonView];
    UIView *hitView = [componentView hitTest:hitPoint withEvent:nil];
    if (hitView != buttonView && hitView != labelView && !is_descendant_of(hitView, buttonView)) {
      fail(std::string("UIKit hitTest at button center missed button/label, got ") +
           (hitView != nil ? NSStringFromClass([hitView class]).UTF8String : "nil"));
      return;
    }
    hitTestPassed = true;

    NSString *initialTitle = label_text(titleView);
    initialLabel = label_text(labelView);
    if (![initialTitle isEqualToString:@"NV Apple Host"] ||
        ![initialLabel isEqualToString:@"Clicks: 0"]) {
      fail(std::string("unexpected initial labels: title='") + initialTitle.UTF8String +
           "' label='" + initialLabel.UTF8String + "'");
      return;
    }

    // Dry-run intrinsic layout measurement through `NV_IFACE_LAYOUT`.
    CGSize measured = CGSizeZero;
    if (![componentView measureNvSurfaceWithMaxWidth:390.0 maxHeight:0.0 outSize:&measured] ||
        measured.width <= 0.0 || measured.height <= 0.0) {
      fail("measureNvSurfaceWithMaxWidth returned invalid size");
      return;
    }

    // Reactive prop mutation through `NV_IFACE_COMPONENT::set_props`.
    if (![componentView applyPropsDictionary:@{@"title" : @"NV iOS Sim E2E"}]) {
      fail("applyPropsDictionary failed");
      return;
    }
    [componentView renderNvFrame];
    pump_main_runloop(0.03);
    postPropsTitle = label_text(titleView);
    if (![postPropsTitle isEqualToString:@"NV iOS Sim E2E"]) {
      fail(std::string("set_props did not update UILabel text, got '") +
           postPropsTitle.UTF8String + "'");
      return;
    }

    // Tap 1: exercise the live NvAppleNodePressRecognizer action path (`_handleNodeTap:`).
    if (![componentView respondsToSelector:@selector(_handleNodeTap:)]) {
      fail("NvUiKitSurfaceView missing _handleNodeTap: recognizer action");
      return;
    }
    [componentView _handleNodeTap:pressRecognizer];
    [componentView renderNvFrame];
    pump_main_runloop(0.03);
    NSString *afterTap1 = label_text(labelView);
    if (![afterTap1 isEqualToString:@"Clicks: 1"]) {
      fail(std::string("first tap via NvAppleNodePressRecognizer did not update label to 'Clicks: 1', got '") +
           afterTap1.UTF8String + "'");
      return;
    }

    // Tap 2: exercise direct press injection at button center and verify outbound events.
    [componentView simulatePressOnNodeId:DemoApp::kButton atPoint:tapPoint];
    [componentView renderNvFrame];
    pump_main_runloop(0.03);
    postTapLabel = label_text(labelView);
    if (![postTapLabel isEqualToString:@"Clicks: 2"]) {
      fail(std::string("second tap did not update label to 'Clicks: 2', got '") +
           postTapLabel.UTF8String + "'");
      return;
    }
    const uint32_t totalEmitted = emittedCount->load(std::memory_order_relaxed);
    if (totalEmitted < 2u) {
      fail("expected >= 2 outbound countChanged events, got " + std::to_string(totalEmitted));
      return;
    }

#if defined(NV_MOD_BLUR) && NV_MOD_BLUR
    // Live UIKit `BlurTablePlugin` + `Nv02Writer` + `NvAppleComponentHost` + `UIVisualEffectView`
    // verification (material equality, zero-realloc steady-state, child container, zero-bounds &
    // radius clamping, r->0 clip restore, live rendered pixels, and leak-free ARC teardown).
    __weak NvAppleBlurSurfaceView *weakBlur = nil;
    @autoreleasepool {
      // Zero-bounds + huge radius must clamp to 0 and never force clipsToBounds.
      NvAppleBlurSurfaceView *zeroBlur = [[NvAppleBlurSurfaceView alloc] initWithFrame:CGRectZero];
      [zeroBlur applyBlurCornerRadius:9999.0];
      if (std::fabs(static_cast<double>(zeroBlur.nvBlurCornerRadius)) > 1e-6 || zeroBlur.clipsToBounds) {
        fail("UIVisualEffectView zero-bounds blur radius clamp failed");
        return;
      }

      RCTNvComponentView *blurRoot =
          [[RCTNvComponentView alloc] initWithFrame:CGRectMake(0.0, 0.0, 300.0, 200.0)];
      [blurRoot registerTablePlugin:nv::blur::apple::make_blur_table_plugin()];
      [componentView.window addSubview:blurRoot];
      NvAppleComponentHost *blurHost = blurRoot.nvHost;
      [blurHost updateSurfaceWidth:300.0f height:200.0f scaleFactor:1.0f];

      constexpr uint32_t kBlurRoot = 1u;
      constexpr uint32_t kBackdrop = 2u;
      constexpr uint32_t kBlur = 3u;
      constexpr uint32_t kChild = 4u;
      nv::host::Nv02Writer w;
      w.create(kBlurRoot);
      w.create(kBackdrop);
      w.create(kBlur);
      w.create(kChild);
      w.set_children(kBlurRoot, std::array<uint32_t, 2>{kBackdrop, kBlur});
      w.set_children(kBlur, std::array<uint32_t, 1>{kChild});
      w.set(kBlurRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(300.0f));
      w.set(kBlurRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(200.0f));
      set_box(w, kBackdrop, 0.0f, 0.0f, 260.0f, 180.0f);
      w.set(kBackdrop, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, 0xFF1E1EE6u);
      set_box(w, kBlur, 20.0f, 20.0f, 200.0f, 100.0f);
      w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 20.0f);
      w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.8f);
      w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_MATERIAL, NV_BLUR_MATERIAL_ULTRA_THIN);
      w.set_f32(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_INTENSITY, 0.75f);
      w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_TINT, 0x80F03C14u);
      set_box(w, kChild, 120.0f, 20.0f, 40.0f, 40.0f);
      w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, 0xFF28DC14u);

      auto submit = [&](uint64_t rev) -> bool {
        const auto bytes = w.finish(rev);
        NSData *data = [NSData dataWithBytes:bytes.data() length:bytes.size()];
        return [blurHost submitNv02Frame:data];
      };
      uint64_t rev = 1u;
      if (!submit(rev++)) {
        fail("BlurTablePlugin initial NV02 frame submit failed");
        return;
      }

      UIView *rawBlur = [blurHost nativeViewForNodeId:kBlur];
      UIView *childView = [blurHost nativeViewForNodeId:kChild];
      if (![rawBlur isKindOfClass:[NvAppleBlurSurfaceView class]] ||
          ![rawBlur isKindOfClass:[UIVisualEffectView class]]) {
        fail("BlurTablePlugin did not realize NvAppleBlurSurfaceView");
        return;
      }
      NvAppleBlurSurfaceView *blurView = (NvAppleBlurSurfaceView *)rawBlur;
      weakBlur = blurView;
      if (childView == nil || childView.superview != blurView.contentView) {
        fail("BlurTablePlugin child was not mounted inside UIVisualEffectView.contentView");
        return;
      }

      // Sweep all 6 BlurMaterial variants and compare actual UIBlurEffectStyle via isEqual:.
      struct IosMatCase {
        uint32_t raw;
        UIBlurEffectStyle style;
      };
      const IosMatCase matCases[] = {
          {NV_BLUR_MATERIAL_ULTRA_THIN, UIBlurEffectStyleSystemUltraThinMaterial},
          {NV_BLUR_MATERIAL_THIN, UIBlurEffectStyleSystemThinMaterial},
          {NV_BLUR_MATERIAL_REGULAR, UIBlurEffectStyleSystemMaterial},
          {NV_BLUR_MATERIAL_THICK, UIBlurEffectStyleSystemThickMaterial},
          {NV_BLUR_MATERIAL_CHROME, UIBlurEffectStyleSystemChromeMaterial},
          {NV_BLUR_MATERIAL_SYSTEM_MATERIAL, UIBlurEffectStyleSystemMaterial},
      };
      for (const auto &mc : matCases) {
        w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_MATERIAL, mc.raw);
        if (!submit(rev++)) {
          fail("BlurTablePlugin material sweep submit failed");
          return;
        }
        UIBlurEffect *expectedEffect = [UIBlurEffect effectWithStyle:mc.style];
        if (blurView.nvBlurMaterialRaw != mc.raw || blurView.effect == nil ||
            ![blurView.effect isEqual:expectedEffect]) {
          fail("UIVisualEffectView effect style mismatch for raw=" + std::to_string(mc.raw));
          return;
        }
      }

      // Steady-state repeated frame with identical style must NOT reallocate UIBlurEffect.
      UIVisualEffect *cachedEffect = blurView.effect;
      w.set_f32(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_INTENSITY, 0.75f);
      if (!submit(rev++) || blurView.effect != cachedEffect) {
        fail("UIVisualEffectView needlessly reallocated UIBlurEffect on unchanged style");
        return;
      }

      // Invalid material (7u) + NaN intensity clamps to REGULAR + 1.0.
      w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_MATERIAL, 7u);
      w.set_f32(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_INTENSITY,
                std::numeric_limits<float>::quiet_NaN());
      if (!submit(rev++) || blurView.nvBlurMaterialRaw != NV_APPLE_BLUR_MATERIAL_REGULAR ||
          ![blurView.effect isEqual:[UIBlurEffect effectWithStyle:UIBlurEffectStyleSystemMaterial]] ||
          std::fabs(blurView.nvBlurIntensity - 1.0f) > 1e-4f ||
          std::fabs(blurView.nvEffectiveAlpha - 0.8f) > 1e-4f) {
        fail("UIVisualEffectView invalid material / NaN intensity clamp failed");
        return;
      }

      // Bounds shrink clamps corner radius; clearing radius to 0 restores clipsToBounds=NO.
      set_box(w, kBlur, 20.0f, 20.0f, 20.0f, 20.0f);
      if (!submit(rev++) || std::fabs(static_cast<double>(blurView.nvBlurCornerRadius) - 10.0) > 1e-3) {
        fail("UIVisualEffectView bounds shrink did not clamp cornerRadius to 10");
        return;
      }
      set_box(w, kBlur, 20.0f, 20.0f, 200.0f, 100.0f);
      w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 0.0f);
      if (!submit(rev++) || std::fabs(static_cast<double>(blurView.nvBlurCornerRadius)) > 1e-3 ||
          blurView.clipsToBounds || blurView.contentView.clipsToBounds) {
        fail("UIVisualEffectView r=0 reset did not restore clipsToBounds=NO");
        return;
      }

      // Render live pixels via drawViewHierarchyInRect: zero tint vs semi-transparent blue tint + r=20 corner + green child.
      w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 20.0f);
      w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 1.0f);
      w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_MATERIAL, NV_BLUR_MATERIAL_REGULAR);
      w.set_f32(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_INTENSITY, 1.0f);
      w.set_none(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_TINT);
      if (!submit(rev++)) {
        fail("BlurTablePlugin zero-tint frame submit failed");
        return;
      }
      [blurRoot layoutIfNeeded];
      pump_main_runloop(0.05);
      std::vector<uint8_t> zeroRgba, tintedRgba;
      size_t imgW = 0, imgH = 0;
      if (!render_view_rgba(blurRoot, zeroRgba, imgW, imgH)) {
        fail("UIGraphicsImageRenderer failed for zero-tint blur scene");
        return;
      }
      const RgbaF zeroInside = sample_rgba(zeroRgba, imgW, imgH, 60, 60);

      w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_TINT, 0x80F03C14u);
      if (!submit(rev++)) {
        fail("BlurTablePlugin tinted frame submit failed");
        return;
      }
      [blurRoot layoutIfNeeded];
      pump_main_runloop(0.05);
      if (!render_view_rgba(blurRoot, tintedRgba, imgW, imgH)) {
        fail("UIGraphicsImageRenderer failed for tinted blur scene");
        return;
      }
      const RgbaF outsidePx = sample_rgba(tintedRgba, imgW, imgH, 10, 10);
      const RgbaF tintedInside = sample_rgba(tintedRgba, imgW, imgH, 60, 60);
      const RgbaF cornerPx = sample_rgba(tintedRgba, imgW, imgH, 21, 21);
      const RgbaF childPx = sample_rgba(tintedRgba, imgW, imgH, 160, 60);
      const bool frosted = (zeroInside.g > outsidePx.g + 0.15) || (zeroInside.r < outsidePx.r - 0.15);
      const bool tinted = tintedInside.b > tintedInside.r + 0.20 &&
                          tintedInside.r < zeroInside.r - 0.20 &&
                          tintedInside.b > zeroInside.b + 0.05 &&
                          tintedInside.b < 0.98;
      if (!(outsidePx.r > 0.70 && outsidePx.b < 0.30) || !frosted || !tinted ||
          !(cornerPx.r > 0.70 && cornerPx.b < 0.30) ||
          !(childPx.g > 0.70 && childPx.r < 0.25 && childPx.b < 0.25)) {
        char buf[384];
        std::snprintf(buf, sizeof(buf),
                      "UIVisualEffectView pixel check failed: out=(%.2f,%.2f,%.2f) zero=(%.2f,%.2f,%.2f) "
                      "tint=(%.2f,%.2f,%.2f) corner=(%.2f,%.2f,%.2f) child=(%.2f,%.2f,%.2f)",
                      outsidePx.r, outsidePx.g, outsidePx.b,
                      zeroInside.r, zeroInside.g, zeroInside.b,
                      tintedInside.r, tintedInside.g, tintedInside.b,
                      cornerPx.r, cornerPx.g, cornerPx.b,
                      childPx.r, childPx.g, childPx.b);
        fail(buf);
        return;
      }

      // Clean node removal & ARC teardown.
      w.set_children(kBlurRoot, std::array<uint32_t, 1>{kBackdrop});
      w.remove(kChild);
      w.remove(kBlur);
      if (!submit(rev++) || [blurHost nativeViewForNodeId:kBlur] != nil || blurView.superview != nil) {
        fail("BlurTablePlugin node removal failed");
        return;
      }
      [blurRoot teardownNvSession];
      [blurRoot removeFromSuperview];
    }
    if (weakBlur != nil) {
      fail("UIVisualEffectView blur surface leaked after BlurTablePlugin teardown");
      return;
    }
    blurUiKitPassed = true;
#else
    blurUiKitPassed = false;
#endif

    std::string ncFailReason;
    nativeCompUiKitPassed =
        run_native_component_uikit_probe(componentView.window, nativeCompUiKitEnabled, ncFailReason);
    if (nativeCompUiKitEnabled && !nativeCompUiKitPassed) {
      fail(ncFailReason.empty() ? "native_component UIKit probe failed" : ncFailReason);
      return;
    }

    if (teardownBlock != nil) {
      teardownBlock();
    }
    const std::string detail = blurUiKitEnabled
        ? "all UIKit + hitTest + recognizer + blur + native_component + libnv_runtime + DemoApp assertions passed"
        : "all UIKit + hitTest + recognizer + native_component + libnv_runtime + DemoApp assertions passed (NV_MOD_BLUR disabled)";
    write_marker_and_exit(true, detail,
                          nodeCount, buttonFrame, hitTestPassed,
                          blurUiKitEnabled, blurUiKitPassed,
                          nativeCompUiKitEnabled, nativeCompUiKitPassed, initialLabel,
                          postPropsTitle, postTapLabel, totalEmitted);
  }];
}

}  // namespace nv::ios::e2e

#endif
