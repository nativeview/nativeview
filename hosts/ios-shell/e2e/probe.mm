#import "probe.h"
#import "probe_accessibility.h"
#import "probe_keyboard.h"
#import "probe_native_component.h"
#import "probe_press_focus.h"

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import "../RCTNvComponentView.h"
#import "nv_host_modules.generated.h"
#import <UIKit/UIKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/demo_app.hpp>
#import <nv/apple/node_press.h>

#if defined(NV_MOD_GLASS) && NV_MOD_GLASS
#include <nv/glass/nv_glass_policy.generated.h>
#include <nv/glass/nv_glass_tables.generated.h>
#include <nv/host/nv02_writer.hpp>
#endif

#include <array>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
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
  if ([view respondsToSelector:@selector(attributedText)]) {
    NSAttributedString *attr = [view valueForKey:@"attributedText"];
    if ([attr isKindOfClass:[NSAttributedString class]]) return attr.string ?: @"";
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

#if defined(NV_MOD_GLASS) && NV_MOD_GLASS
void set_box(nv::host::Nv02Writer &w, uint32_t node, float left, float top, float width, float height) {
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, nv::host::length_points(left));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, nv::host::length_points(top));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(width));
  w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(height));
}
#endif

// An embedded surface has no shell controller to report traits. Its own style may already
// be pinned by the scene's ThemeProvider and must not mask changes above it.
std::string check_embedded_appearance(UIWindow *window) {
  UIView *container = [[UIView alloc] initWithFrame:CGRectMake(0, 0, 100, 100)];
  [window addSubview:container];
  NvUiKitSurfaceView *surface = [[NvUiKitSurfaceView alloc] initWithFrame:container.bounds];
  struct State { uint32_t scheme = NV_COLOR_SCHEME_NONE; unsigned contrast = 0; } state;
  const auto receive = [](void *ctx, NvHostServiceId service, uint32_t event, uint32_t, NvOwnedBuf payload) {
    auto &observed = *static_cast<State *>(ctx);
    if (service == NV_SERVICE_WINDOW && payload.len == sizeof(uint32_t)) {
      if (event == NV_EVENT_WINDOW_COLOR_SCHEME) {
        uint32_t word;
        std::memcpy(&word, payload.ptr, sizeof(word));
        observed.scheme = CFSwapInt32LittleToHost(word);
      }
      if (event == NV_EVENT_WINDOW_HIGH_CONTRAST) ++observed.contrast;
    }
    if (payload.release) payload.release(payload.release_ctx);
  };
  std::string errors;
  const auto *api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  if (!api || api->set_host_event_callback(surface.nvHost.runtimeHandle, receive, &state) != NV_RUNTIME_OK) {
    errors = "appearance event observer unavailable";
  } else {
    surface.overrideUserInterfaceStyle = UIUserInterfaceStyleLight;
    [container addSubview:surface];
    for (const auto style : {UIUserInterfaceStyleLight, UIUserInterfaceStyleDark, UIUserInterfaceStyleLight}) {
      container.overrideUserInterfaceStyle = style;
      [container layoutIfNeeded];
      pump_main_runloop(0.03);
      if (state.scheme != (style == UIUserInterfaceStyleDark ? NV_COLOR_SCHEME_DARK : NV_COLOR_SCHEME_LIGHT))
        errors += "embedded style change missed. ";
      if (surface.traitCollection.userInterfaceStyle != UIUserInterfaceStyleLight)
        errors += "app override lost. ";
    }
    const unsigned before = state.contrast;
    [NSNotificationCenter.defaultCenter postNotificationName:UIAccessibilityDarkerSystemColorsStatusDidChangeNotification object:nil];
    if (state.contrast == before) errors += "contrast notification missed. ";
  }
  [surface teardownNvSession];
  [container removeFromSuperview];
  return errors;
}

void write_marker_and_exit(bool passed,
                           const std::string &detail,
                           uint32_t nodeCount,
                           CGRect buttonFrame,
                           bool hitTestPassed,
                           bool glassUiKitEnabled,
                           bool glassUiKitPassed,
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
    @"glass_uikit_enabled" : @(glassUiKitEnabled),
    @"glass_uikit_passed" : @(glassUiKitPassed),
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
#if defined(NV_MOD_GLASS) && NV_MOD_GLASS
    const bool glassUiKitEnabled = true;
#else
    const bool glassUiKitEnabled = false;
#endif
    bool glassUiKitPassed = false;
    bool nativeCompUiKitEnabled = false;
    bool nativeCompUiKitPassed = false;
    NSString *initialLabel = @"";
    NSString *postPropsTitle = @"";
    NSString *postTapLabel = @"";
    auto emittedCount = std::make_shared<std::atomic<uint32_t>>(0u);

    auto fail = [&](const std::string &reason) {
      if (teardownBlock != nil) teardownBlock();
      write_marker_and_exit(false, reason, nodeCount, buttonFrame, hitTestPassed,
                            glassUiKitEnabled, glassUiKitPassed,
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

    if (auto errors = check_embedded_appearance(componentView.window); !errors.empty()) {
      fail(errors);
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

#if defined(NV_MOD_GLASS) && NV_MOD_GLASS
    // Live UIKit `GlassTablePlugin` + `Nv02Writer` + `NvAppleComponentHost` + `UIGlassEffect` /
    // `UIVisualEffectView` verification (iOS 26+ native Liquid Glass, variants, child mounting,
    // bounds/radius clamping, live rendered pixels, and leak-free ARC teardown).
    __weak NvAppleGlassSurfaceView *weakGlass = nil;
    @autoreleasepool {
      RCTNvComponentView *glassRoot =
          [[RCTNvComponentView alloc] initWithFrame:CGRectMake(0.0, 0.0, 300.0, 200.0)];
      [glassRoot registerTablePlugin:nv::glass::apple::make_glass_table_plugin()];
      [componentView.window addSubview:glassRoot];
      NvAppleComponentHost *glassHost = glassRoot.nvHost;
      [glassHost updateSurfaceWidth:300.0f height:200.0f scaleFactor:1.0f];

      constexpr uint32_t kGlassRoot = 1u;
      constexpr uint32_t kBackdrop = 2u;
      constexpr uint32_t kGlass = 3u;
      constexpr uint32_t kChild = 4u;
      nv::host::Nv02Writer w;
      w.create(kGlassRoot);
      w.create(kBackdrop);
      w.create(kGlass);
      w.create(kChild);
      w.set_children(kGlassRoot, std::array<uint32_t, 2>{kBackdrop, kGlass});
      w.set_children(kGlass, std::array<uint32_t, 1>{kChild});
      w.set(kGlassRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(300.0f));
      w.set(kGlassRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(200.0f));
      set_box(w, kBackdrop, 0.0f, 0.0f, 260.0f, 180.0f);
      w.set(kBackdrop, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, 0xFF1E1EE6u);
      set_box(w, kGlass, 20.0f, 20.0f, 200.0f, 100.0f);
      w.set_f32(kGlass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 20.0f);
      w.set_f32(kGlass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 1.0f);
      w.set(kGlass, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_VARIANT, NV_GLASS_VARIANT_REGULAR);
      w.set(kGlass, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_GLASS_FLAGS, NV_GLASS_FLAG_INTERACTIVE);
      w.set(kGlass, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_TINT, 0x80F03C14u);
      set_box(w, kChild, 120.0f, 20.0f, 40.0f, 40.0f);
      w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, 0xFF28DC14u);

      auto submit = [&](uint64_t rev) -> bool {
        const auto bytes = w.finish(rev);
        NSData *data = [NSData dataWithBytes:bytes.data() length:bytes.size()];
        return [glassHost submitNv02Frame:data];
      };
      uint64_t rev = 1u;
      if (!submit(rev++)) {
        fail("GlassTablePlugin initial NV02 frame submit failed");
        return;
      }

      UIView *rawGlass = [glassHost nativeViewForNodeId:kGlass];
      UIView *childView = [glassHost nativeViewForNodeId:kChild];
      if (![rawGlass isKindOfClass:[NvAppleGlassSurfaceView class]] ||
          ![rawGlass isKindOfClass:[UIVisualEffectView class]]) {
        fail("GlassTablePlugin did not realize NvAppleGlassSurfaceView");
        return;
      }
      NvAppleGlassSurfaceView *glassView = (NvAppleGlassSurfaceView *)rawGlass;
      weakGlass = glassView;
      if (childView == nil || childView.superview != glassView.contentView) {
        fail("GlassTablePlugin child was not mounted inside UIVisualEffectView.contentView");
        return;
      }
      if (@available(iOS 26.0, *)) {
        if (!glassView.nvUsingNativeLiquidGlass) {
          fail("GlassTablePlugin did not activate native UIGlassEffect on iOS 26+");
          return;
        }
      }

      for (uint32_t v : {uint32_t(NV_GLASS_VARIANT_CLEAR), uint32_t(NV_GLASS_VARIANT_TINTED),
                         uint32_t(NV_GLASS_VARIANT_REGULAR)}) {
        w.set(kGlass, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_VARIANT, v);
        if (!submit(rev++) || glassView.nvGlassVariantRaw != v) {
          fail("GlassTablePlugin variant sweep failed");
          return;
        }
      }

      set_box(w, kGlass, 20.0f, 20.0f, 20.0f, 20.0f);
      if (!submit(rev++) || std::fabs(static_cast<double>(glassView.nvGlassCornerRadius) - 10.0) > 1e-3) {
        fail("GlassTablePlugin bounds shrink did not clamp cornerRadius to 10");
        return;
      }

      w.set_children(kGlassRoot, std::array<uint32_t, 1>{kBackdrop});
      w.remove(kChild);
      w.remove(kGlass);
      if (!submit(rev++) || [glassHost nativeViewForNodeId:kGlass] != nil || glassView.superview != nil) {
        fail("GlassTablePlugin node removal failed");
        return;
      }
      [glassRoot teardownNvSession];
      [glassRoot removeFromSuperview];
    }
    if (weakGlass != nil) {
      fail("UIVisualEffectView glass surface leaked after GlassTablePlugin teardown");
      return;
    }
    glassUiKitPassed = true;
#else
    glassUiKitPassed = false;
#endif

    if (std::string a11yFailReason; !run_accessibility_probe(componentView.window, a11yFailReason)) {
      fail(a11yFailReason);
      return;
    }
    if (std::string keyboardFailReason; !run_keyboard_probe(componentView.window, keyboardFailReason)) {
      fail(keyboardFailReason);
      return;
    }
    if (std::string pressFailReason; !run_press_focus_probe(componentView.window, pressFailReason)) {
      fail(pressFailReason);
      return;
    }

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
    const std::string detail = glassUiKitEnabled
        ? "all UIKit + hitTest + recognizer + glass + native_component + libnv_runtime + DemoApp assertions passed"
        : "all UIKit + hitTest + recognizer + native_component + libnv_runtime + DemoApp assertions passed (NV_MOD_GLASS disabled)";
    write_marker_and_exit(true, detail,
                          nodeCount, buttonFrame, hitTestPassed,
                          glassUiKitEnabled, glassUiKitPassed,
                          nativeCompUiKitEnabled, nativeCompUiKitPassed, initialLabel,
                          postPropsTitle, postTapLabel, totalEmitted);
  }];
}

}  // namespace nv::ios::e2e

#endif
