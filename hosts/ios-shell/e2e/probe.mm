#import "probe.h"

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import "../RCTNvComponentView.h"
#import <UIKit/UIKit.h>
#import <nv/apple/demo_app.hpp>
#import <nv/apple/node_press.h>

#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <string>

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

void pump_main_runloop(double seconds) {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:seconds]];
}

void write_marker_and_exit(bool passed,
                           const std::string &detail,
                           uint32_t nodeCount,
                           CGRect buttonFrame,
                           NSString *initialLabel,
                           NSString *postPropsTitle,
                           NSString *postTapLabel,
                           uint32_t emittedCount) {
  NSString *status = passed ? @"PASS" : @"FAIL";
  NSString *escapedDetail =
      [@(detail.c_str()) stringByReplacingOccurrencesOfString:@"\"" withString:@"'"];
  NSString *json = [NSString
      stringWithFormat:
          @"{\"status\":\"%@\",\"detail\":\"%@\",\"node_count\":%u,"
           "\"button_frame\":[%.1f,%.1f,%.1f,%.1f],\"initial_label\":\"%@\","
           "\"post_props_title\":\"%@\",\"post_tap_label\":\"%@\",\"emitted_events\":%u}\n",
          status,
          escapedDetail,
          nodeCount,
          buttonFrame.origin.x,
          buttonFrame.origin.y,
          buttonFrame.size.width,
          buttonFrame.size.height,
          initialLabel ?: @"",
          postPropsTitle ?: @"",
          postTapLabel ?: @"",
          emittedCount];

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
    NSString *initialLabel = @"";
    NSString *postPropsTitle = @"";
    NSString *postTapLabel = @"";
    auto emittedCount = std::make_shared<std::atomic<uint32_t>>(0u);

    auto fail = [&](const std::string &reason) {
      if (teardownBlock != nil) teardownBlock();
      write_marker_and_exit(false, reason, nodeCount, buttonFrame, initialLabel, postPropsTitle,
                            postTapLabel, emittedCount->load(std::memory_order_relaxed));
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
    if (!buttonView.userInteractionEnabled || !nv::apple::takes_node_presses(buttonView)) {
      fail("button UIView missing interaction / NvAppleNodePressRecognizer");
      return;
    }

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

    // Synthesize two real presses through the UIKit surface and verify state + UILabel + events.
    const CGPoint tapPoint =
        CGPointMake(CGRectGetMidX(buttonView.bounds), CGRectGetMidY(buttonView.bounds));
    [componentView simulatePressOnNodeId:DemoApp::kButton atPoint:tapPoint];
    [componentView renderNvFrame];
    pump_main_runloop(0.03);
    NSString *afterTap1 = label_text(labelView);
    if (![afterTap1 isEqualToString:@"Clicks: 1"]) {
      fail(std::string("first tap did not update label to 'Clicks: 1', got '") +
           afterTap1.UTF8String + "'");
      return;
    }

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

    if (teardownBlock != nil) {
      teardownBlock();
    }
    write_marker_and_exit(true, "all UIKit + libnv_runtime + DemoApp assertions passed",
                          nodeCount, buttonFrame, initialLabel, postPropsTitle, postTapLabel,
                          totalEmitted);
  });
}

}  // namespace nv::ios::e2e

#endif
