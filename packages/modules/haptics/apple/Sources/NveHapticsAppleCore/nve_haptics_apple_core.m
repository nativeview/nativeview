#import "nve_haptics_apple_core.h"

#if !__has_feature(objc_arc)
#error "nve_haptics_apple_core.m requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
#elif TARGET_OS_IOS
#import <UIKit/UIKit.h>
#elif TARGET_OS_WATCH
#import <WatchKit/WatchKit.h>
#endif

#if TARGET_OS_OSX || TARGET_OS_IOS
static void nve_haptics_run_on_main_async(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}
#endif

#if TARGET_OS_OSX
static void perform_ns_haptic(NSHapticFeedbackPattern pattern) {
  nve_haptics_run_on_main_async(^{
    @autoreleasepool {
      id<NSHapticFeedbackPerformer> performer = [NSHapticFeedbackManager defaultPerformer];
      if (performer != nil) {
        [performer performFeedbackPattern:pattern
                          performanceTime:NSHapticFeedbackPerformanceTimeDefault];
      }
    }
  });
}
#elif TARGET_OS_IOS
typedef struct {
  __strong UIImpactFeedbackGenerator *light;
  __strong UIImpactFeedbackGenerator *medium;
  __strong UIImpactFeedbackGenerator *heavy;
  __strong UIImpactFeedbackGenerator *soft;
  __strong UIImpactFeedbackGenerator *rigid;
  __strong UINotificationFeedbackGenerator *notification;
  __strong UISelectionFeedbackGenerator *selection;
} NveIosHapticCache;

static NveIosHapticCache *ios_haptic_cache(void) {
  static NveIosHapticCache s_cache;
  static dispatch_once_t s_once;
  dispatch_once(&s_once, ^{
    s_cache.light = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleLight];
    s_cache.medium = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleMedium];
    s_cache.heavy = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleHeavy];
    s_cache.soft = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleSoft];
    s_cache.rigid = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleRigid];
    s_cache.notification = [[UINotificationFeedbackGenerator alloc] init];
    s_cache.selection = [[UISelectionFeedbackGenerator alloc] init];
    [s_cache.light prepare];
    [s_cache.medium prepare];
    [s_cache.heavy prepare];
    [s_cache.soft prepare];
    [s_cache.rigid prepare];
    [s_cache.notification prepare];
    [s_cache.selection prepare];
  });
  return &s_cache;
}
#endif

int32_t nve_haptics_apple_impact(uint8_t style) {
  if (style < NVE_HAPTICS_IMPACT_LIGHT || style > NVE_HAPTICS_IMPACT_RIGID) {
    return NVE_HAPTICS_APPLE_INVALID_ARG;
  }
#if TARGET_OS_OSX
  NSHapticFeedbackPattern pattern = NSHapticFeedbackPatternLevelChange;
  switch (style) {
    case NVE_HAPTICS_IMPACT_LIGHT:
    case NVE_HAPTICS_IMPACT_SOFT:
      pattern = NSHapticFeedbackPatternAlignment;
      break;
    case NVE_HAPTICS_IMPACT_MEDIUM:
      pattern = NSHapticFeedbackPatternGeneric;
      break;
    case NVE_HAPTICS_IMPACT_HEAVY:
    case NVE_HAPTICS_IMPACT_RIGID:
      pattern = NSHapticFeedbackPatternLevelChange;
      break;
    default:
      return NVE_HAPTICS_APPLE_INVALID_ARG;
  }
  perform_ns_haptic(pattern);
  return NVE_HAPTICS_APPLE_OK;
#elif TARGET_OS_IOS
  nve_haptics_run_on_main_async(^{
    @autoreleasepool {
      NveIosHapticCache *cache = ios_haptic_cache();
      UIImpactFeedbackGenerator *gen = cache->medium;
      switch (style) {
        case NVE_HAPTICS_IMPACT_LIGHT:
          gen = cache->light;
          break;
        case NVE_HAPTICS_IMPACT_MEDIUM:
          gen = cache->medium;
          break;
        case NVE_HAPTICS_IMPACT_HEAVY:
          gen = cache->heavy;
          break;
        case NVE_HAPTICS_IMPACT_SOFT:
          gen = cache->soft;
          break;
        case NVE_HAPTICS_IMPACT_RIGID:
          gen = cache->rigid;
          break;
        default:
          return;
      }
      [gen impactOccurred];
      [gen prepare];
    }
  });
  return NVE_HAPTICS_APPLE_OK;
#elif TARGET_OS_WATCH
  @autoreleasepool {
    const WKHapticType wk =
        (style == NVE_HAPTICS_IMPACT_HEAVY || style == NVE_HAPTICS_IMPACT_RIGID)
            ? WKHapticTypeDirectionUp
            : WKHapticTypeClick;
    [[WKInterfaceDevice currentDevice] playHaptic:wk];
  }
  return NVE_HAPTICS_APPLE_OK;
#else
  return NVE_HAPTICS_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_haptics_apple_notification(uint8_t kind) {
  if (kind < NVE_HAPTICS_NOTIFY_SUCCESS || kind > NVE_HAPTICS_NOTIFY_ERROR) {
    return NVE_HAPTICS_APPLE_INVALID_ARG;
  }
#if TARGET_OS_OSX
  const NSHapticFeedbackPattern pattern = (kind == NVE_HAPTICS_NOTIFY_ERROR)
                                              ? NSHapticFeedbackPatternLevelChange
                                              : NSHapticFeedbackPatternGeneric;
  perform_ns_haptic(pattern);
  return NVE_HAPTICS_APPLE_OK;
#elif TARGET_OS_IOS
  UINotificationFeedbackType ui_type = UINotificationFeedbackTypeSuccess;
  switch (kind) {
    case NVE_HAPTICS_NOTIFY_SUCCESS:
      ui_type = UINotificationFeedbackTypeSuccess;
      break;
    case NVE_HAPTICS_NOTIFY_WARNING:
      ui_type = UINotificationFeedbackTypeWarning;
      break;
    case NVE_HAPTICS_NOTIFY_ERROR:
      ui_type = UINotificationFeedbackTypeError;
      break;
    default:
      return NVE_HAPTICS_APPLE_INVALID_ARG;
  }
  nve_haptics_run_on_main_async(^{
    @autoreleasepool {
      NveIosHapticCache *cache = ios_haptic_cache();
      [cache->notification notificationOccurred:ui_type];
      [cache->notification prepare];
    }
  });
  return NVE_HAPTICS_APPLE_OK;
#elif TARGET_OS_WATCH
  @autoreleasepool {
    WKHapticType wk = WKHapticTypeSuccess;
    switch (kind) {
      case NVE_HAPTICS_NOTIFY_SUCCESS:
        wk = WKHapticTypeSuccess;
        break;
      case NVE_HAPTICS_NOTIFY_WARNING:
        wk = WKHapticTypeNotification;
        break;
      case NVE_HAPTICS_NOTIFY_ERROR:
        wk = WKHapticTypeFailure;
        break;
      default:
        return NVE_HAPTICS_APPLE_INVALID_ARG;
    }
    [[WKInterfaceDevice currentDevice] playHaptic:wk];
  }
  return NVE_HAPTICS_APPLE_OK;
#else
  return NVE_HAPTICS_APPLE_UNSUPPORTED;
#endif
}

int32_t nve_haptics_apple_selection(void) {
#if TARGET_OS_OSX
  perform_ns_haptic(NSHapticFeedbackPatternAlignment);
  return NVE_HAPTICS_APPLE_OK;
#elif TARGET_OS_IOS
  nve_haptics_run_on_main_async(^{
    @autoreleasepool {
      NveIosHapticCache *cache = ios_haptic_cache();
      [cache->selection selectionChanged];
      [cache->selection prepare];
    }
  });
  return NVE_HAPTICS_APPLE_OK;
#elif TARGET_OS_WATCH
  @autoreleasepool {
    [[WKInterfaceDevice currentDevice] playHaptic:WKHapticTypeClick];
  }
  return NVE_HAPTICS_APPLE_OK;
#else
  return NVE_HAPTICS_APPLE_UNSUPPORTED;
#endif
}
