// macOS `NSHapticFeedbackManager` performer used by `nve::haptics_qt::QtHapticsHost`.
#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>

namespace nve::haptics_qt::detail {

bool perform_macos_haptic_pattern(int pattern_id) noexcept {
  @try {
    NSHapticFeedbackPattern pattern = NSHapticFeedbackPatternGeneric;
    switch (pattern_id) {
      case 1: pattern = NSHapticFeedbackPatternAlignment; break;
      case 2: pattern = NSHapticFeedbackPatternLevelChange; break;
      case 0:
      default: pattern = NSHapticFeedbackPatternGeneric; break;
    }
    void (^perform)(void) = ^{
      @try {
        @autoreleasepool {
          id<NSHapticFeedbackPerformer> performer = [NSHapticFeedbackManager defaultPerformer];
          if (performer != nil) {
            [performer performFeedbackPattern:pattern
                              performanceTime:NSHapticFeedbackPerformanceTimeDefault];
          }
        }
      } @catch (NSException*) {
      }
    };
    if ([NSThread isMainThread]) {
      @autoreleasepool {
        id<NSHapticFeedbackPerformer> performer = [NSHapticFeedbackManager defaultPerformer];
        if (performer == nil) return false;
        [performer performFeedbackPattern:pattern
                          performanceTime:NSHapticFeedbackPerformanceTimeDefault];
        return true;
      }
    }
    dispatch_async(dispatch_get_main_queue(), perform);
    return true;
  } @catch (NSException*) {
    return false;
  }
}

}  // namespace nve::haptics_qt::detail
