#import "NveHapticsApple.h"

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>
#import <dispatch/dispatch.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#else
#import <AppKit/AppKit.h>
#endif

namespace nve::haptics::apple {

namespace {

void run_on_main(void (^block)(void)) {
  if (NSThread.isMainThread) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}

#if TARGET_OS_IPHONE
struct IosHapticCache {
  UIImpactFeedbackGenerator *light = nil;
  UIImpactFeedbackGenerator *medium = nil;
  UIImpactFeedbackGenerator *heavy = nil;
  UIImpactFeedbackGenerator *soft = nil;
  UIImpactFeedbackGenerator *rigid = nil;
  UINotificationFeedbackGenerator *notification = nil;
  UISelectionFeedbackGenerator *selection = nil;

  static IosHapticCache &main_thread_cache() {
    static auto *const kCache = new IosHapticCache();
    if (kCache->light == nil) {
      kCache->light = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleLight];
      kCache->medium = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleMedium];
      kCache->heavy = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleHeavy];
      kCache->soft = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleSoft];
      kCache->rigid = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleRigid];
      kCache->notification = [[UINotificationFeedbackGenerator alloc] init];
      kCache->selection = [[UISelectionFeedbackGenerator alloc] init];
      [kCache->light prepare];
      [kCache->medium prepare];
      [kCache->heavy prepare];
      [kCache->soft prepare];
      [kCache->rigid prepare];
      [kCache->notification prepare];
      [kCache->selection prepare];
    }
    return *kCache;
  }
};
#else
void perform_ns_haptic(NSHapticFeedbackPattern pattern) {
  run_on_main(^{
    @autoreleasepool {
      id<NSHapticFeedbackPerformer> performer = [NSHapticFeedbackManager defaultPerformer];
      if (performer != nil) {
        [performer performFeedbackPattern:pattern performanceTime:NSHapticFeedbackPerformanceTimeDefault];
      }
    }
  });
}
#endif

}  // namespace

void AppleHapticsHost::impact(NveSurfaceToken /*surface*/, nve::hybrid::ImpactStyle style) {
  @autoreleasepool {
    using nve::hybrid::ImpactStyle;
#if TARGET_OS_IPHONE
    run_on_main(^{
      auto &cache = IosHapticCache::main_thread_cache();
      UIImpactFeedbackGenerator *gen = cache.medium;
      switch (style) {
        case ImpactStyle::Light:
          gen = cache.light;
          break;
        case ImpactStyle::Medium:
          gen = cache.medium;
          break;
        case ImpactStyle::Heavy:
          gen = cache.heavy;
          break;
        case ImpactStyle::Soft:
          gen = cache.soft;
          break;
        case ImpactStyle::Rigid:
          gen = cache.rigid;
          break;
      }
      [gen impactOccurred];
      [gen prepare];
    });
#else
    NSHapticFeedbackPattern pattern = NSHapticFeedbackPatternLevelChange;
    switch (style) {
      case ImpactStyle::Light:
      case ImpactStyle::Soft:
        pattern = NSHapticFeedbackPatternAlignment;
        break;
      case ImpactStyle::Medium:
      case ImpactStyle::Heavy:
      case ImpactStyle::Rigid:
        pattern = NSHapticFeedbackPatternLevelChange;
        break;
    }
    perform_ns_haptic(pattern);
#endif
  }
}

void AppleHapticsHost::notification(NveSurfaceToken /*surface*/, nve::hybrid::NotificationHaptic kind) {
  @autoreleasepool {
    using nve::hybrid::NotificationHaptic;
#if TARGET_OS_IPHONE
    UINotificationFeedbackType ui_type = UINotificationFeedbackTypeSuccess;
    switch (kind) {
      case NotificationHaptic::Success:
        ui_type = UINotificationFeedbackTypeSuccess;
        break;
      case NotificationHaptic::Warning:
        ui_type = UINotificationFeedbackTypeWarning;
        break;
      case NotificationHaptic::Error:
        ui_type = UINotificationFeedbackTypeError;
        break;
    }
    run_on_main(^{
      auto &cache = IosHapticCache::main_thread_cache();
      [cache.notification notificationOccurred:ui_type];
      [cache.notification prepare];
    });
#else
    (void)kind;
    perform_ns_haptic(NSHapticFeedbackPatternGeneric);
#endif
  }
}

void AppleHapticsHost::selection(NveSurfaceToken /*surface*/) {
  @autoreleasepool {
#if TARGET_OS_IPHONE
    run_on_main(^{
      auto &cache = IosHapticCache::main_thread_cache();
      [cache.selection selectionChanged];
      [cache.selection prepare];
    });
#else
    perform_ns_haptic(NSHapticFeedbackPatternAlignment);
#endif
  }
}

}  // namespace nve::haptics::apple
