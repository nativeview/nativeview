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

#if TARGET_OS_IPHONE
void run_on_main(void (^block)(void)) {
  if (NSThread.isMainThread) {
    block();
  } else {
    dispatch_async(dispatch_get_main_queue(), block);
  }
}
#else
void perform_ns_haptic(NSHapticFeedbackPattern pattern) {
  id<NSHapticFeedbackPerformer> performer = [NSHapticFeedbackManager defaultPerformer];
  if (performer == nil) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NSHapticFeedbackManager unavailable");
  }
  [performer performFeedbackPattern:pattern performanceTime:NSHapticFeedbackPerformanceTimeDefault];
}
#endif

}  // namespace

void AppleHapticsHost::impact(NveSurfaceToken /*surface*/, nve::hybrid::ImpactStyle style) {
  @autoreleasepool {
    using nve::hybrid::ImpactStyle;
#if TARGET_OS_IPHONE
    UIImpactFeedbackStyle ui_style = UIImpactFeedbackStyleMedium;
    switch (style) {
      case ImpactStyle::Light:
        ui_style = UIImpactFeedbackStyleLight;
        break;
      case ImpactStyle::Medium:
        ui_style = UIImpactFeedbackStyleMedium;
        break;
      case ImpactStyle::Heavy:
        ui_style = UIImpactFeedbackStyleHeavy;
        break;
      case ImpactStyle::Soft:
        ui_style = UIImpactFeedbackStyleSoft;
        break;
      case ImpactStyle::Rigid:
        ui_style = UIImpactFeedbackStyleRigid;
        break;
    }
    run_on_main(^{
      UIImpactFeedbackGenerator *gen = [[UIImpactFeedbackGenerator alloc] initWithStyle:ui_style];
      [gen prepare];
      [gen impactOccurred];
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
      UINotificationFeedbackGenerator *gen = [[UINotificationFeedbackGenerator alloc] init];
      [gen prepare];
      [gen notificationOccurred:ui_type];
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
      UISelectionFeedbackGenerator *gen = [[UISelectionFeedbackGenerator alloc] init];
      [gen prepare];
      [gen selectionChanged];
    });
#else
    perform_ns_haptic(NSHapticFeedbackPatternAlignment);
#endif
  }
}

}  // namespace nve::haptics::apple
