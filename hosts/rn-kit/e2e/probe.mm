#import <UIKit/UIKit.h>
#import <nv/apple/node_press.h>
#import <nv/apple/uikit_surface_view.h>
#include <nv/host/bin_codec.hpp>

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <span>
#include <string>
#include <string_view>
#include <vector>

@interface EmbedCardComponentView : NvUiKitSurfaceView
@end

namespace {

struct IncrementEvent {
  int64_t new_count = -1;
  std::string source;
};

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

void collect_labels(UIView *root, NSMutableArray<UIView *> *out) {
  if ([root isKindOfClass:[UILabel class]] || [root respondsToSelector:@selector(attributedText)]) {
    [out addObject:root];
  }
  for (UIView *sub in root.subviews) {
    collect_labels(sub, out);
  }
}

UIView *_Nullable find_label(UIView *root, NSString *expected) {
  NSMutableArray<UIView *> *labels = [NSMutableArray array];
  collect_labels(root, labels);
  for (UIView *lbl in labels) {
    if ([label_text(lbl) isEqualToString:expected]) {
      return lbl;
    }
  }
  return nil;
}

bool is_descendant(UIView *_Nullable view, UIView *ancestor) {
  for (UIView *cur = view; cur != nil; cur = cur.superview) {
    if (cur == ancestor) return true;
  }
  return false;
}

void pump_main_runloop(double seconds) {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:seconds]];
}

NSData *encode_embed_card_props() {
  nv::host::BinWriter w;
  auto m = w.begin_map(5);
  w.write_map_key("title");
  w.write_str("RN Sim E2E");
  w.write_map_key("count");
  w.write_i64(3);
  w.write_map_key("tone");
  w.write_i64(2);
  w.write_map_key("tags");
  {
    auto arr = w.begin_array(2);
    w.write_str("rust");
    w.write_str("fabric");
    w.end(arr);
  }
  w.write_map_key("badge");
  {
    auto b = w.begin_map(2);
    w.write_map_key("label");
    w.write_str("RN");
    w.write_map_key("highlighted");
    w.write_bool(true);
    w.end(b);
  }
  w.end(m);
  return [NSData dataWithBytes:w.bytes().data() length:w.bytes().size()];
}

NSData *encode_empty_map() {
  nv::host::BinWriter w;
  auto m = w.begin_map(0);
  w.end(m);
  return [NSData dataWithBytes:w.bytes().data() length:w.bytes().size()];
}

bool decode_increment_event(NSData *payload, IncrementEvent &out) {
  const auto *bytes = static_cast<const uint8_t *>(payload.bytes);
  const size_t len = static_cast<size_t>(payload.length);
  if (bytes == nullptr || len == 0u) return false;
  nv::host::BinReader r(std::span<const uint8_t>(bytes, len));
  if (r.peek_tag() != nv::host::BinTag::Map) return false;
  auto m = r.begin_map();
  for (uint32_t i = 0; i < m.count && r.ok(); ++i) {
    const std::string_view k = r.read_map_key();
    if (k == "new_count") {
      out.new_count = r.read_i64();
    } else if (k == "source") {
      out.source = std::string(r.read_str());
    } else {
      r.skip_value();
    }
  }
  r.end(m);
  return r.ok();
}

double finite_or_zero(CGFloat v) {
  return std::isfinite(static_cast<double>(v)) ? static_cast<double>(v) : 0.0;
}

[[noreturn]] void write_marker_and_exit(bool passed, NSMutableDictionary<NSString *, id> *fields) {
  fields[@"status"] = passed ? @"PASS" : @"FAIL";
  NSError *err = nil;
  NSData *data = [NSJSONSerialization dataWithJSONObject:fields
                                                 options:NSJSONWritingSortedKeys
                                                   error:&err];
  NSString *json = data != nil
      ? [[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] stringByAppendingString:@"\n"]
      : @"{\"status\":\"FAIL\",\"detail\":\"NSJSONSerialization failed\"}\n";
  std::fprintf(passed ? stdout : stderr, "NV_RN_E2E_RESULT: %s", json.UTF8String);
  std::fflush(stdout);
  std::fflush(stderr);
  NSString *resultPath = NSProcessInfo.processInfo.environment[@"NV_RN_E2E_RESULT_PATH"];
  if (resultPath.length > 0) {
    [json writeToFile:resultPath atomically:YES encoding:NSUTF8StringEncoding error:nil];
  }
  _exit(passed ? 0 : 1);
}

void run_probe(UIWindow *window) {
  dispatch_async(dispatch_get_main_queue(), ^{
    NSMutableDictionary<NSString *, id> *fields = [NSMutableDictionary dictionaryWithDictionary:@{
      @"default_interface_resolved" : @NO,
      @"node_count" : @0,
      @"measured_size" : @[ @0.0, @0.0 ],
      @"post_props_title" : @"",
      @"post_props_count" : @"",
      @"post_props_badge" : @"",
      @"press_recognizer_attached" : @NO,
      @"hit_test_passed" : @NO,
      @"post_tap_count" : @"",
      @"post_reset_count" : @"",
      @"tap_event_source" : @"",
      @"reset_event_source" : @"",
      @"increment_event_count" : @0,
      @"teardown_deallocated" : @NO,
      @"detail" : @"",
    }];

    auto fail = [&](const std::string &reason, NvUiKitSurfaceView *_Nullable view) -> void {
      if (view != nil) [view teardownNvSession];
      fields[@"detail"] = @(reason.c_str());
      write_marker_and_exit(false, fields);
    };

    __weak EmbedCardComponentView *weakCard = nil;
    @autoreleasepool {
      UIViewController *vc = [[UIViewController alloc] init];
      vc.view.backgroundColor = UIColor.blackColor;
      EmbedCardComponentView *card =
          [[EmbedCardComponentView alloc] initWithFrame:CGRectMake(0, 0, 390, 320)];
      weakCard = card;
      [vc.view addSubview:card];
      window.rootViewController = vc;
      [window makeKeyAndVisible];
      [vc.view layoutIfNeeded];
      pump_main_runloop(0.05);

      auto events = std::make_shared<std::vector<IncrementEvent>>();
      card.onNvEventBytes = ^(NSString *eventName, NSData *payloadBytes) {
        if ([eventName isEqualToString:@"on_increment"]) {
          IncrementEvent ev{};
          if (decode_increment_event(payloadBytes, ev)) {
            events->push_back(std::move(ev));
          }
        }
      };

      // `ComponentViewBase::initWithFrame:` already auto-attaches `[self defaultNvGetInterface]`.
      NvGetInterfaceFn iface = [card defaultNvGetInterface];
      if (iface == nullptr) {
        fail("EmbedCardComponentView defaultNvGetInterface returned NULL", card);
        return;
      }
      fields[@"default_interface_resolved"] = @YES;

      [card renderNvFrame];
      [card layoutIfNeeded];
      pump_main_runloop(0.05);

      const uint32_t nodeCount = card.nvNodeCount;
      fields[@"node_count"] = @(nodeCount);
      if (nodeCount < 5u) {
        fail("expected >= 5 rendered EmbedCard nodes, got " + std::to_string(nodeCount), card);
        return;
      }

      if (![card applyNvPropsBytes:encode_embed_card_props()]) {
        fail("applyNvPropsBytes failed", card);
        return;
      }
      [card renderNvFrame];
      [card layoutIfNeeded];
      pump_main_runloop(0.05);

      if (find_label(card, @"RN Sim E2E") == nil ||
          find_label(card, @"Count: 3") == nil ||
          find_label(card, @"RN") == nil ||
          find_label(card, @"#rust") == nil ||
          find_label(card, @"#fabric") == nil) {
        fail("expected EmbedCard UILabel subviews not found after binary set_props", card);
        return;
      }
      fields[@"post_props_title"] = @"RN Sim E2E";
      fields[@"post_props_count"] = @"Count: 3";
      fields[@"post_props_badge"] = @"RN";

      const CGSize measured = [card sizeThatFits:CGSizeMake(390.0, 0.0)];
      fields[@"measured_size"] = @[ @(finite_or_zero(measured.width)), @(finite_or_zero(measured.height)) ];
      if (measured.width <= 0.0 || measured.height <= 0.0) {
        fail("EmbedCardComponentView sizeThatFits returned invalid size", card);
        return;
      }

      UIView *incLabel = find_label(card, @"+1 Increment");
      UIView *incButton = incLabel.superview;
      if (incLabel == nil || incButton == nil || incButton.tag <= 0) {
        fail("could not find '+1 Increment' button subview with valid node tag", card);
        return;
      }

      NvAppleNodePressRecognizer *pressRecognizer = nil;
      for (UIGestureRecognizer *gr in incButton.gestureRecognizers) {
        if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) {
          pressRecognizer = (NvAppleNodePressRecognizer *)gr;
          break;
        }
      }
      if (!incButton.userInteractionEnabled || pressRecognizer == nil ||
          !pressRecognizer.enabled || pressRecognizer.view != incButton) {
        fail("'+1 Increment' button missing enabled NvAppleNodePressRecognizer", card);
        return;
      }
      fields[@"press_recognizer_attached"] = @YES;

      const CGPoint tapPoint = CGPointMake(CGRectGetMidX(incButton.bounds), CGRectGetMidY(incButton.bounds));
      const CGPoint hitPoint = [card convertPoint:tapPoint fromView:incButton];
      UIView *hitView = [card hitTest:hitPoint withEvent:nil];
      if (!is_descendant(hitView, incButton)) {
        fail("UIKit hitTest at '+1 Increment' center missed button", card);
        return;
      }
      fields[@"hit_test_passed"] = @YES;

      [card simulatePressOnNodeId:static_cast<uint32_t>(incButton.tag) atPoint:tapPoint];
      [card renderNvFrame];
      pump_main_runloop(0.05);

      if (find_label(card, @"Count: 4") == nil) {
        fail("tap did not increment count to 'Count: 4'", card);
        return;
      }
      fields[@"post_tap_count"] = @"Count: 4";
      if (events->empty() || events->back().new_count != 4 || events->back().source != "button") {
        fail("missing expected binary on_increment(4, 'button') event", card);
        return;
      }
      fields[@"tap_event_source"] = @(events->back().source.c_str());

      [card dispatchNvCustomEvent:@"reset_count" payloadBytes:encode_empty_map()];
      [card renderNvFrame];
      pump_main_runloop(0.05);

      if (find_label(card, @"Count: 0") == nil) {
        fail("reset_count did not reset count to 'Count: 0'", card);
        return;
      }
      fields[@"post_reset_count"] = @"Count: 0";
      if (events->empty() || events->back().new_count != 0 || events->back().source != "reset") {
        fail("missing expected binary on_increment(0, 'reset') event", card);
        return;
      }
      fields[@"reset_event_source"] = @(events->back().source.c_str());
      fields[@"increment_event_count"] = @(static_cast<NSUInteger>(events->size()));

      card.onNvEventBytes = nil;
      [card teardownNvSession];
      [card removeFromSuperview];
      window.rootViewController = nil;
    }
    pump_main_runloop(0.05);
    if (weakCard != nil) {
      fail("EmbedCardComponentView leaked after teardownNvSession + removeFromSuperview", nil);
      return;
    }
    fields[@"teardown_deallocated"] = @YES;
    fields[@"detail"] = @"all RN kit ObjC++ + EmbedCardComponentView + NvRuntime.xcframework + NvEmbedCardCore.xcframework + live UIKit Simulator assertions passed";
    write_marker_and_exit(true, fields);
  });
}

}  // namespace

@interface NvRnKitE2ESceneDelegate : UIResponder <UIWindowSceneDelegate>
@property (nonatomic, strong) UIWindow *window;
@end

@implementation NvRnKitE2ESceneDelegate
- (void)scene:(UIScene *)scene
    willConnectToSession:(UISceneSession *)session
                 options:(UISceneConnectionOptions *)connectionOptions {
  (void)session;
  (void)connectionOptions;
  if (![scene isKindOfClass:[UIWindowScene class]]) return;
  UIWindowScene *ws = (UIWindowScene *)scene;
  self.window = [[UIWindow alloc] initWithWindowScene:ws];
  run_probe(self.window);
}
@end

@interface NvRnKitE2EAppDelegate : UIResponder <UIApplicationDelegate>
@end

@implementation NvRnKitE2EAppDelegate
- (UISceneConfiguration *)application:(UIApplication *)application
    configurationForConnectingSceneSession:(UISceneSession *)connectingSceneSession
                                   options:(UISceneConnectionOptions *)options {
  (void)application;
  (void)options;
  UISceneConfiguration *cfg = [[UISceneConfiguration alloc]
      initWithName:@"Default Configuration"
       sessionRole:connectingSceneSession.role];
  cfg.delegateClass = [NvRnKitE2ESceneDelegate class];
  return cfg;
}
@end

int main(int argc, char *argv[]) {
  @autoreleasepool {
    return UIApplicationMain(argc, argv, nil, NSStringFromClass([NvRnKitE2EAppDelegate class]));
  }
}
