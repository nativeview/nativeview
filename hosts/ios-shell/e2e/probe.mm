#import "probe.h"

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import "../RCTNvComponentView.h"
#import "nv_host_modules.generated.h"
#import <UIKit/UIKit.h>
#import <nv/apple/demo_app.hpp>
#import <nv/apple/node_press.h>

#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstdlib>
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

void write_marker_and_exit(bool passed,
                           const std::string &detail,
                           uint32_t nodeCount,
                           CGRect buttonFrame,
                           bool hitTestPassed,
                           bool blurUiKitPassed,
                           NSString *initialLabel,
                           NSString *postPropsTitle,
                           NSString *postTapLabel,
                           uint32_t emittedCount) {
  NSDictionary<NSString *, id> *payload = @{
    @"status" : passed ? @"PASS" : @"FAIL",
    @"detail" : @(detail.c_str()),
    @"node_count" : @(nodeCount),
    @"hit_test_passed" : @(hitTestPassed),
    @"blur_uikit_passed" : @(blurUiKitPassed),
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
  dispatch_async(dispatch_get_main_queue(), ^{
    using nv::apple::DemoApp;

    uint32_t nodeCount = 0;
    CGRect buttonFrame = CGRectZero;
    bool hitTestPassed = false;
    bool blurUiKitPassed = false;
    NSString *initialLabel = @"";
    NSString *postPropsTitle = @"";
    NSString *postTapLabel = @"";
    auto emittedCount = std::make_shared<std::atomic<uint32_t>>(0u);

    auto fail = [&](const std::string &reason) {
      if (teardownBlock != nil) teardownBlock();
      write_marker_and_exit(false, reason, nodeCount, buttonFrame, hitTestPassed, blurUiKitPassed,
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
    // Live UIKit `UIVisualEffectView` verification for `packages/modules/blur/apple`.
    __weak NvAppleBlurSurfaceView *weakBlur = nil;
    @autoreleasepool {
      NvAppleBlurSurfaceView *blurView =
          [[NvAppleBlurSurfaceView alloc] initWithFrame:CGRectMake(12.0, 12.0, 180.0, 90.0)];
      weakBlur = blurView;
      [componentView addSubview:blurView];
      [blurView applyBlurCornerRadius:18.0];
      for (uint32_t mat = NV_APPLE_BLUR_MATERIAL_ULTRA_THIN;
           mat <= NV_APPLE_BLUR_MATERIAL_SYSTEM_MATERIAL; ++mat) {
        [blurView applyBlurMaterialRaw:mat
                             intensity:0.75f
                               hasTint:YES
                              tintRgba:0x80F03C14u
                           baseOpacity:0.8f
                               visible:YES];
        if (![blurView isKindOfClass:[UIVisualEffectView class]] ||
            ![blurView.effect isKindOfClass:[UIBlurEffect class]] ||
            blurView.nvBlurMaterialRaw != mat) {
          fail("UIVisualEffectView blur material mismatch for raw=" + std::to_string(mat));
          return;
        }
      }
      // Invalid material clamps to regular; corner radius + tint + effective alpha verified.
      [blurView applyBlurMaterialRaw:7u
                           intensity:0.75f
                             hasTint:YES
                            tintRgba:0x80F03C14u
                         baseOpacity:0.8f
                             visible:YES];
      [blurView layoutIfNeeded];
      CGFloat tintAlpha = 0.0;
      [blurView.contentView.backgroundColor getRed:nil green:nil blue:nil alpha:&tintAlpha];
      if (blurView.nvBlurMaterialRaw != NV_APPLE_BLUR_MATERIAL_REGULAR ||
          std::fabs(blurView.nvEffectiveAlpha - 0.6f) > 1e-4f ||
          std::fabs(static_cast<float>(blurView.alpha) - 0.6f) > 1e-4f ||
          std::fabs(static_cast<double>(blurView.nvBlurCornerRadius) - 18.0) > 1e-3 ||
          !blurView.clipsToBounds ||
          std::fabs(static_cast<double>(blurView.contentView.layer.cornerRadius) - 18.0) > 1e-3 ||
          !blurView.contentView.clipsToBounds ||
          std::fabs(static_cast<double>(tintAlpha) - (128.0 / 255.0)) > 0.02) {
        fail("UIVisualEffectView blur properties/radius/tint invariants failed");
        return;
      }
      [blurView applyBlurMaterialRaw:NV_APPLE_BLUR_MATERIAL_REGULAR
                           intensity:1.0f
                             hasTint:NO
                            tintRgba:0u
                         baseOpacity:1.0f
                             visible:YES];
      CGFloat clearedAlpha = 1.0;
      [blurView.contentView.backgroundColor getRed:nil green:nil blue:nil alpha:&clearedAlpha];
      if (blurView.nvHasTint || clearedAlpha > 0.01) {
        fail("UIVisualEffectView tint clear failed");
        return;
      }
      [blurView removeFromSuperview];
    }
    if (weakBlur != nil) {
      fail("UIVisualEffectView blur surface leaked after removeFromSuperview");
      return;
    }
    blurUiKitPassed = true;
#else
    blurUiKitPassed = true;
#endif

    if (teardownBlock != nil) {
      teardownBlock();
    }
    write_marker_and_exit(true, "all UIKit + hitTest + recognizer + blur + libnv_runtime + DemoApp assertions passed",
                          nodeCount, buttonFrame, hitTestPassed, blurUiKitPassed, initialLabel,
                          postPropsTitle, postTapLabel, totalEmitted);
  });
}

}  // namespace nv::ios::e2e

#endif
