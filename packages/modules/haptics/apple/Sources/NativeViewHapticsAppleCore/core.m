#import "nv/haptics/apple/core.h"

#if !__has_feature(objc_arc)
#error "core.m requires Objective-C ARC (-fobjc-arc)"
#endif

#import <Foundation/Foundation.h>
#import <TargetConditionals.h>

#if TARGET_OS_OSX
#include <stdatomic.h>
#import <AppKit/AppKit.h>
#elif TARGET_OS_IOS
#import <UIKit/UIKit.h>
#elif TARGET_OS_WATCH
#import <WatchKit/WatchKit.h>
#endif

#if TARGET_OS_IOS
static void nv_haptics_run_on_main_async(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}
#endif

#if TARGET_OS_OSX
static _Atomic uint64_t s_macos_haptic_gen = 0;

static void perform_ns_haptic_now(NSHapticFeedbackPattern pattern) {
  @autoreleasepool {
    id<NSHapticFeedbackPerformer> performer = [NSHapticFeedbackManager defaultPerformer];
    if (performer != nil) {
      [performer performFeedbackPattern:pattern
                        performanceTime:NSHapticFeedbackPerformanceTimeNow];
    }
  }
}

static void perform_ns_haptic(NSHapticFeedbackPattern pattern) {
  const uint64_t gen =
      atomic_fetch_add_explicit(&s_macos_haptic_gen, 1, memory_order_relaxed) + 1;
  if ([NSThread isMainThread]) {
    perform_ns_haptic_now(pattern);
  } else {
    dispatch_async(dispatch_get_main_queue(), ^{
      if (atomic_load_explicit(&s_macos_haptic_gen, memory_order_relaxed) == gen) {
        perform_ns_haptic_now(pattern);
      }
    });
  }
}

static void perform_ns_haptic_sequence(const NSHapticFeedbackPattern *patterns,
                                       const int64_t *delays_ms,
                                       size_t count) {
  if (count == 0) {
    return;
  }
  const uint64_t gen =
      atomic_fetch_add_explicit(&s_macos_haptic_gen, 1, memory_order_relaxed) + 1;
  const NSHapticFeedbackPattern first = patterns[0];
  if ([NSThread isMainThread]) {
    perform_ns_haptic_now(first);
  } else {
    dispatch_async(dispatch_get_main_queue(), ^{
      if (atomic_load_explicit(&s_macos_haptic_gen, memory_order_relaxed) == gen) {
        perform_ns_haptic_now(first);
      }
    });
  }
  for (size_t i = 1; i < count; ++i) {
    const NSHapticFeedbackPattern next = patterns[i];
    const int64_t delay_ns = delays_ms[i] * (int64_t)NSEC_PER_MSEC;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, delay_ns), dispatch_get_main_queue(), ^{
      if (atomic_load_explicit(&s_macos_haptic_gen, memory_order_relaxed) == gen) {
        perform_ns_haptic_now(next);
      }
    });
  }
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
} NvIosHapticCache;

static NvIosHapticCache *ios_haptic_cache(void) {
  static NvIosHapticCache s_cache;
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

int32_t nv_haptics_apple_impact(uint8_t style) {
  if (style < NV_HAPTICS_IMPACT_LIGHT || style > NV_HAPTICS_IMPACT_RIGID) {
    return NV_HAPTICS_APPLE_INVALID_ARG;
  }
#if TARGET_OS_OSX
  NSHapticFeedbackPattern pattern = NSHapticFeedbackPatternLevelChange;
  switch (style) {
    case NV_HAPTICS_IMPACT_LIGHT:
    case NV_HAPTICS_IMPACT_SOFT:
      pattern = NSHapticFeedbackPatternAlignment;
      break;
    case NV_HAPTICS_IMPACT_MEDIUM:
      pattern = NSHapticFeedbackPatternGeneric;
      break;
    case NV_HAPTICS_IMPACT_HEAVY:
    case NV_HAPTICS_IMPACT_RIGID:
      pattern = NSHapticFeedbackPatternLevelChange;
      break;
    default:
      return NV_HAPTICS_APPLE_INVALID_ARG;
  }
  perform_ns_haptic(pattern);
  return NV_HAPTICS_APPLE_OK;
#elif TARGET_OS_IOS
  nv_haptics_run_on_main_async(^{
    @autoreleasepool {
      NvIosHapticCache *cache = ios_haptic_cache();
      UIImpactFeedbackGenerator *gen = cache->medium;
      switch (style) {
        case NV_HAPTICS_IMPACT_LIGHT:
          gen = cache->light;
          break;
        case NV_HAPTICS_IMPACT_MEDIUM:
          gen = cache->medium;
          break;
        case NV_HAPTICS_IMPACT_HEAVY:
          gen = cache->heavy;
          break;
        case NV_HAPTICS_IMPACT_SOFT:
          gen = cache->soft;
          break;
        case NV_HAPTICS_IMPACT_RIGID:
          gen = cache->rigid;
          break;
        default:
          return;
      }
      [gen impactOccurred];
      [gen prepare];
    }
  });
  return NV_HAPTICS_APPLE_OK;
#elif TARGET_OS_WATCH
  @autoreleasepool {
    const WKHapticType wk =
        (style == NV_HAPTICS_IMPACT_HEAVY || style == NV_HAPTICS_IMPACT_RIGID)
            ? WKHapticTypeDirectionUp
            : WKHapticTypeClick;
    [[WKInterfaceDevice currentDevice] playHaptic:wk];
  }
  return NV_HAPTICS_APPLE_OK;
#else
  return NV_HAPTICS_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_haptics_apple_notification(uint8_t kind) {
  if (kind < NV_HAPTICS_NOTIFY_SUCCESS || kind > NV_HAPTICS_NOTIFY_ERROR) {
    return NV_HAPTICS_APPLE_INVALID_ARG;
  }
#if TARGET_OS_OSX
  switch (kind) {
    case NV_HAPTICS_NOTIFY_SUCCESS: {
      const NSHapticFeedbackPattern patterns[2] = {
          NSHapticFeedbackPatternAlignment,
          NSHapticFeedbackPatternLevelChange,
      };
      const int64_t delays_ms[2] = {0, 90};
      perform_ns_haptic_sequence(patterns, delays_ms, 2);
      return NV_HAPTICS_APPLE_OK;
    }
    case NV_HAPTICS_NOTIFY_WARNING: {
      const NSHapticFeedbackPattern patterns[2] = {
          NSHapticFeedbackPatternLevelChange,
          NSHapticFeedbackPatternGeneric,
      };
      const int64_t delays_ms[2] = {0, 120};
      perform_ns_haptic_sequence(patterns, delays_ms, 2);
      return NV_HAPTICS_APPLE_OK;
    }
    case NV_HAPTICS_NOTIFY_ERROR: {
      const NSHapticFeedbackPattern patterns[3] = {
          NSHapticFeedbackPatternLevelChange,
          NSHapticFeedbackPatternLevelChange,
          NSHapticFeedbackPatternLevelChange,
      };
      const int64_t delays_ms[3] = {0, 80, 160};
      perform_ns_haptic_sequence(patterns, delays_ms, 3);
      return NV_HAPTICS_APPLE_OK;
    }
    default:
      return NV_HAPTICS_APPLE_INVALID_ARG;
  }
#elif TARGET_OS_IOS
  UINotificationFeedbackType ui_type = UINotificationFeedbackTypeSuccess;
  switch (kind) {
    case NV_HAPTICS_NOTIFY_SUCCESS:
      ui_type = UINotificationFeedbackTypeSuccess;
      break;
    case NV_HAPTICS_NOTIFY_WARNING:
      ui_type = UINotificationFeedbackTypeWarning;
      break;
    case NV_HAPTICS_NOTIFY_ERROR:
      ui_type = UINotificationFeedbackTypeError;
      break;
    default:
      return NV_HAPTICS_APPLE_INVALID_ARG;
  }
  nv_haptics_run_on_main_async(^{
    @autoreleasepool {
      NvIosHapticCache *cache = ios_haptic_cache();
      [cache->notification notificationOccurred:ui_type];
      [cache->notification prepare];
    }
  });
  return NV_HAPTICS_APPLE_OK;
#elif TARGET_OS_WATCH
  @autoreleasepool {
    WKHapticType wk = WKHapticTypeSuccess;
    switch (kind) {
      case NV_HAPTICS_NOTIFY_SUCCESS:
        wk = WKHapticTypeSuccess;
        break;
      case NV_HAPTICS_NOTIFY_WARNING:
        wk = WKHapticTypeNotification;
        break;
      case NV_HAPTICS_NOTIFY_ERROR:
        wk = WKHapticTypeFailure;
        break;
      default:
        return NV_HAPTICS_APPLE_INVALID_ARG;
    }
    [[WKInterfaceDevice currentDevice] playHaptic:wk];
  }
  return NV_HAPTICS_APPLE_OK;
#else
  return NV_HAPTICS_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_haptics_apple_selection(void) {
#if TARGET_OS_OSX
  perform_ns_haptic(NSHapticFeedbackPatternAlignment);
  return NV_HAPTICS_APPLE_OK;
#elif TARGET_OS_IOS
  nv_haptics_run_on_main_async(^{
    @autoreleasepool {
      NvIosHapticCache *cache = ios_haptic_cache();
      [cache->selection selectionChanged];
      [cache->selection prepare];
    }
  });
  return NV_HAPTICS_APPLE_OK;
#elif TARGET_OS_WATCH
  @autoreleasepool {
    [[WKInterfaceDevice currentDevice] playHaptic:WKHapticTypeClick];
  }
  return NV_HAPTICS_APPLE_OK;
#else
  return NV_HAPTICS_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_haptics_apple_interaction(uint8_t kind) {
  if (kind < NV_HAPTICS_INTERACTION_TOGGLE_ON || kind > NV_HAPTICS_INTERACTION_LONG_PRESS) {
    return NV_HAPTICS_APPLE_INVALID_ARG;
  }
#if TARGET_OS_OSX
  NSHapticFeedbackPattern pattern = NSHapticFeedbackPatternGeneric;
  switch (kind) {
    case NV_HAPTICS_INTERACTION_TOGGLE_ON:
      pattern = NSHapticFeedbackPatternLevelChange;
      break;
    case NV_HAPTICS_INTERACTION_TOGGLE_OFF:
      pattern = NSHapticFeedbackPatternAlignment;
      break;
    case NV_HAPTICS_INTERACTION_LONG_PRESS:
      pattern = NSHapticFeedbackPatternGeneric;
      break;
    default:
      return NV_HAPTICS_APPLE_INVALID_ARG;
  }
  perform_ns_haptic(pattern);
  return NV_HAPTICS_APPLE_OK;
#elif TARGET_OS_IOS
  nv_haptics_run_on_main_async(^{
    @autoreleasepool {
      NvIosHapticCache *cache = ios_haptic_cache();
      UIImpactFeedbackGenerator *gen = cache->light;
      switch (kind) {
        case NV_HAPTICS_INTERACTION_TOGGLE_ON:
          gen = cache->light;
          break;
        case NV_HAPTICS_INTERACTION_TOGGLE_OFF:
          gen = cache->soft;
          break;
        case NV_HAPTICS_INTERACTION_LONG_PRESS:
          gen = cache->heavy;
          break;
        default:
          return;
      }
      [gen impactOccurred];
      [gen prepare];
    }
  });
  return NV_HAPTICS_APPLE_OK;
#elif TARGET_OS_WATCH
  @autoreleasepool {
    WKHapticType wk = WKHapticTypeClick;
    switch (kind) {
      case NV_HAPTICS_INTERACTION_TOGGLE_ON:
        wk = WKHapticTypeDirectionUp;
        break;
      case NV_HAPTICS_INTERACTION_TOGGLE_OFF:
        wk = WKHapticTypeDirectionDown;
        break;
      case NV_HAPTICS_INTERACTION_LONG_PRESS:
        wk = WKHapticTypeClick;
        break;
      default:
        return NV_HAPTICS_APPLE_INVALID_ARG;
    }
    [[WKInterfaceDevice currentDevice] playHaptic:wk];
  }
  return NV_HAPTICS_APPLE_OK;
#else
  return NV_HAPTICS_APPLE_UNSUPPORTED;
#endif
}

int32_t nv_haptics_apple_prepare(uint8_t style) {
  if (style < NV_HAPTICS_STYLE_SELECTION || style > NV_HAPTICS_STYLE_LONG_PRESS) {
    return NV_HAPTICS_APPLE_INVALID_ARG;
  }
#if TARGET_OS_IOS
  nv_haptics_run_on_main_async(^{
    @autoreleasepool {
      NvIosHapticCache *cache = ios_haptic_cache();
      UIFeedbackGenerator *gen = cache->selection;
      switch (style) {
        case NV_HAPTICS_STYLE_SELECTION:
          gen = cache->selection;
          break;
        case NV_HAPTICS_STYLE_IMPACT_LIGHT:
        case NV_HAPTICS_STYLE_TOGGLE_ON:
          gen = cache->light;
          break;
        case NV_HAPTICS_STYLE_IMPACT_MEDIUM:
          gen = cache->medium;
          break;
        case NV_HAPTICS_STYLE_IMPACT_HEAVY:
        case NV_HAPTICS_STYLE_LONG_PRESS:
          gen = cache->heavy;
          break;
        case NV_HAPTICS_STYLE_IMPACT_SOFT:
        case NV_HAPTICS_STYLE_TOGGLE_OFF:
          gen = cache->soft;
          break;
        case NV_HAPTICS_STYLE_IMPACT_RIGID:
          gen = cache->rigid;
          break;
        case NV_HAPTICS_STYLE_NOTIFICATION_SUCCESS:
        case NV_HAPTICS_STYLE_NOTIFICATION_WARNING:
        case NV_HAPTICS_STYLE_NOTIFICATION_ERROR:
          gen = cache->notification;
          break;
        default:
          return;
      }
      [gen prepare];
    }
  });
  return NV_HAPTICS_APPLE_OK;
#elif TARGET_OS_OSX || TARGET_OS_WATCH
  /* Force Touch performer and WatchKit require no explicit generator warm-up. */
  return NV_HAPTICS_APPLE_OK;
#else
  return NV_HAPTICS_APPLE_UNSUPPORTED;
#endif
}
